use super::*;
use crate::core::composer::{compose_sources, ComposeOptions, SourceInput};
use crate::core::config_engine::merge_config_yaml;
use crate::core::i18n::{self, Language};
use crate::core::models::{
    AppSettings, CompositionSourceMode, Egress, GroupTargetRef, LegacyCustomGroupOverrideV1,
    LegacyCustomRuleOverrideV1, LegacyGroupRefV1, LegacyOverrideConfigV1, LegacyRuleTargetV1,
    NodeRef, OverrideFileV2, Placement, PlacementPosition, Policy, ProfileGroupRef, Rule,
    Scheduler, TargetRef, OVERRIDES_VERSION_V2,
};
use crate::core::paths::AppPaths;
use crate::core::profile_store;
use regex::Regex;
use serde_yaml_ng::Value;

fn full_source<'a>(id: &'a str, label: &'a str, raw: &'a str) -> SourceInput<'a> {
    SourceInput {
        profile_id: id,
        label,
        mode: CompositionSourceMode::Full,
        raw_yaml: raw,
        dialer_proxy: None,
    }
}

fn sample_topology() -> ComposedTopology {
    let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "HK 02", type: ss, server: 1.1.1.2, port: 443 }
  - { name: "JP Tokyo 01", type: ss, server: 1.1.1.3, port: 443 }
  - { name: "US West", type: ss, server: 1.1.1.4, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 1.1.1.5, port: 1 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "JP Tokyo 01", "流媒体", "DIRECT"]
  - name: "流媒体"
    type: select
    proxies: ["HK 01", "US West"]
rules:
  - DOMAIN-SUFFIX,netflix.com,流媒体
  - MATCH,节点选择
"#;
    compose_sources(
        &[full_source("p1", "Main", raw)],
        &ComposeOptions::default(),
    )
    .unwrap()
    .topology
}

fn sample_topology_with_provider() -> ComposedTopology {
    let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 1.1.1.5, port: 1 }
proxy-providers:
  prov1:
    type: http
    url: https://example.com/sub.yaml
    path: ./prov1.yaml
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
rules:
  - MATCH,节点选择
"#;
    compose_sources(
        &[full_source("p1", "Main", raw)],
        &ComposeOptions::default(),
    )
    .unwrap()
    .topology
}

fn diag_codes(plan: &CompiledPolicyPlan) -> Vec<&str> {
    plan.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

#[test]
fn filter_regex_escapes_tokens_and_wraps_non_capturing_groups() {
    let include =
        filter::normalize_tokens(&["  HK  ".into(), "sg.node".into(), "".into(), "HK".into()]);
    assert_eq!(include, vec!["HK", "sg.node"]);
    let f = filter::build_filter_regex(&include, Some("^JP|SG$")).unwrap();
    assert_eq!(f, r"(?:(?i)(?:HK|sg\.node))|(?:^JP|SG$)");
    let re = Regex::new(&f).unwrap();
    assert!(re.is_match("hk 01"));
    assert!(re.is_match("sg.node"));
    assert!(!re.is_match("sgXnode"));
    assert!(re.is_match("JP 01"));
    assert!(re.is_match("my SG"));

    let ex = filter::build_exclude_filter_regex(&["test".into()], Some("^AD"));
    assert!(ex.starts_with(&format!("(?:{})", filter::INFO_NODE_EXCLUDE_FILTER)));
    assert!(ex.contains("(?:(?i)(?:test))"));
    assert!(ex.contains("(?:^AD)"));
    let ex_re = Regex::new(&ex).unwrap();
    assert!(ex_re.is_match("剩余流量：10G"));
    assert!(ex_re.is_match("剩余 143.07 GB · 01-01 发放新流量 | 其中 43.40 GB 于 01-01 到期"));
    assert!(ex_re.is_match("流量：100GB"));
    assert!(ex_re.is_match("TEST 01"));
    assert!(ex_re.is_match("AD-01"));
    assert!(!ex_re.is_match("HK 01"));
    assert!(!ex_re.is_match("中国香港-HK-1-流量倍率:0.7"));
    assert!(!ex_re.is_match("荷兰-NL-4-流量倍率:0.1"));
}

#[test]
fn filter_egress_static_empty_errors_without_provider_but_allows_with_provider() {
    let no_prov = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![Policy {
            id: "pol-empty001".into(),
            name: "NoMatch".into(),
            enabled: true,
            egress: Egress::Filter {
                include: vec!["NONEXISTENT".into()],
                exclude: vec![],
                custom_filter: None,
                custom_exclude: None,
            },
            scheduler: Scheduler::Select,
            merged_groups: vec![],
            matched_rules: vec![],
            placements: vec![Placement {
                parent: GroupTargetRef::MainGroup,
                position: PlacementPosition::Last,
            }],
        }],
        rules: vec![],
    };
    let plan = compile(Some(&no_prov), &overrides);
    assert!(diag_codes(&plan).contains(&diagnostics::FILTER_EGRESS_EMPTY));
    assert!(plan.has_errors());

    let with_prov = sample_topology_with_provider();
    let plan_with_prov = compile(Some(&with_prov), &overrides);
    assert!(!plan_with_prov.has_errors());
    assert!(plan_with_prov.groups[0].proxies.is_empty());
    assert_eq!(plan_with_prov.groups[0].use_providers, vec!["prov1"]);
    assert!(plan_with_prov.groups[0].filter.is_some());
    assert!(plan_with_prov.groups[0].exclude_filter.is_some());
}

#[test]
fn node_ref_missing_is_always_error_even_with_proxy_providers() {
    // Confirmed empirically against real `mihomo -t` binary.
    let with_prov = sample_topology_with_provider();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![Policy {
            id: "pol-manual01".into(),
            name: "Manual".into(),
            enabled: true,
            egress: Egress::Manual {
                nodes: vec![NodeRef::Node {
                    name: "ProviderOnlyNode".into(),
                }],
            },
            scheduler: Scheduler::Select,
            merged_groups: vec![],
            matched_rules: vec![],
            placements: vec![Placement {
                parent: GroupTargetRef::MainGroup,
                position: PlacementPosition::First,
            }],
        }],
        rules: vec![],
    };
    let plan = compile(Some(&with_prov), &overrides);
    let diag = plan
        .diagnostics
        .iter()
        .find(|d| d.code == diagnostics::NODE_REF_MISSING)
        .expect("node-ref-missing diagnostic expected");
    assert_eq!(diag.severity, DiagnosticSeverity::Error);
    assert!(plan.has_errors());
}

#[test]
fn placement_first_last_index_are_deterministic_and_dedup_manual() {
    let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "JP 01", type: ss, server: 1.1.1.2, port: 443 }
proxy-groups:
  - name: "Main"
    type: select
    proxies: ["HK 01", "JP 01", "DIRECT"]
rules:
  - MATCH,Main
"#;
    let composed = compose_sources(
        &[full_source("p1", "Main", raw)],
        &ComposeOptions::default(),
    )
    .unwrap();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-first001".into(),
                name: "FirstA".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::MainGroup,
                    position: PlacementPosition::First,
                }],
            },
            Policy {
                id: "pol-first002".into(),
                name: "FirstB".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "JP 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::MainGroup,
                    position: PlacementPosition::First,
                }],
            },
            Policy {
                id: "pol-last0001".into(),
                name: "LastC".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::MainGroup,
                    position: PlacementPosition::Last,
                }],
            },
            Policy {
                id: "pol-idx00001".into(),
                name: "IndexD".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::MainGroup,
                    position: PlacementPosition::Index { index: 3 },
                }],
            },
        ],
        rules: vec![],
    };

    let merged = merge_config_yaml(Some(&composed), &AppSettings::default(), &overrides).unwrap();
    let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
    let main_group = parsed["proxy-groups"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|g| g["name"].as_str() == Some("Main"))
        .unwrap();
    let members: Vec<&str> = main_group["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // FirstA, FirstB keep declaration order at front; LastC appended at end; IndexD inserted at 3.
    assert_eq!(
        members,
        vec!["FirstA", "FirstB", "HK 01", "IndexD", "JP 01", "DIRECT", "LastC"]
    );

    // Manual + placement duplicate member emits warning and keeps placement position.
    let dup_overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-parent01".into(),
                name: "ParentPol".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![
                        NodeRef::Node {
                            name: "HK 01".into(),
                        },
                        NodeRef::Policy {
                            id: "pol-child001".into(),
                        },
                    ],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::MainGroup,
                    position: PlacementPosition::First,
                }],
            },
            Policy {
                id: "pol-child001".into(),
                name: "ChildPol".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "JP 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::Policy {
                        id: "pol-parent01".into(),
                    },
                    position: PlacementPosition::First,
                }],
            },
        ],
        rules: vec![],
    };
    let plan = compile(Some(&composed.topology), &dup_overrides);
    assert!(diag_codes(&plan).contains(&diagnostics::PLACEMENT_DUPLICATE_MEMBER));
    // The deduplicated manual edge must no longer be reported as a referrer.
    let child_summary = plan
        .policies
        .iter()
        .find(|p| p.id == "pol-child001")
        .unwrap();
    assert!(child_summary.referenced_by_policies.is_empty());
    let merged =
        merge_config_yaml(Some(&composed), &AppSettings::default(), &dup_overrides).unwrap();
    let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
    let parent = parsed["proxy-groups"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|g| g["name"].as_str() == Some("ParentPol"))
        .unwrap();
    let members: Vec<&str> = parent["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(members, vec!["ChildPol", "HK 01"]);
}

#[test]
fn policy_cycle_from_manual_members_reports_egress_field() {
    let topology = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-cycle001".into(),
                name: "CycleA".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Policy {
                        id: "pol-cycle002".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-cycle002".into(),
                name: "CycleB".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Policy {
                        id: "pol-cycle001".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
        ],
        rules: vec![],
    };
    let plan = compile(Some(&topology), &overrides);
    let cycle = plan
        .diagnostics
        .iter()
        .find(|d| d.code == diagnostics::POLICY_CYCLE)
        .expect("cycle diagnostic");
    assert_eq!(cycle.field.as_deref(), Some("egress.nodes"));
}

#[test]
fn disabled_policy_inert_rules_match_fallback_and_no_unused_stack() {
    let topology = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-off00001".into(),
                name: "DisabledPol".into(),
                enabled: false,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::MainGroup],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-onlyoff1".into(),
                name: "OnlyRefsDisabled".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::Policy {
                        id: "pol-off00001".into(),
                    },
                    position: PlacementPosition::First,
                }],
            },
            Policy {
                id: "pol-empty002".into(),
                name: "ManualOnlyDisabled".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Policy {
                        id: "pol-off00001".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
        ],
        rules: vec![
            Rule {
                id: "rule-00000001".into(),
                condition: "DOMAIN-SUFFIX,openai.com".into(),
                target: TargetRef::Policy {
                    id: "pol-off00001".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
            Rule {
                id: "rule-00000002".into(),
                condition: "MATCH".into(),
                target: TargetRef::Policy {
                    id: "pol-off00001".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
        ],
    };

    let plan = compile(Some(&topology), &overrides);
    // Ordinary rule skipped; MATCH rule fell back to mainGroup (`节点选择`).
    assert_eq!(plan.compiled_rules.len(), 1);
    assert_eq!(plan.compiled_rules[0].line, "MATCH,节点选择");
    // Disabled policy alias must not apply.
    assert!(plan.target_rewrites.is_empty());
    // Manual policy whose only member is disabled emits manual-egress-empty error.
    assert!(diag_codes(&plan).contains(&diagnostics::MANUAL_EGRESS_EMPTY));
    // `policy-unused` must NOT stack on a policy that already received `policy-disabled-referenced`.
    assert!(!plan
        .diagnostics
        .iter()
        .any(|d| d.owner.id == "pol-onlyoff1" && d.code == diagnostics::POLICY_UNUSED));
    assert!(
        plan.diagnostics
            .iter()
            .any(|d| d.owner.id == "pol-onlyoff1"
                && d.code == diagnostics::POLICY_DISABLED_REFERENCED)
    );
}

#[test]
fn alias_conflict_and_name_id_validations_and_match_not_last() {
    let topology = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "bad-id".into(),
                name: "".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec![],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-badsched".into(),
                name: "BadSchedRegex".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec![],
                    exclude: vec![],
                    custom_filter: Some("[invalid".into()),
                    custom_exclude: None,
                },
                scheduler: Scheduler::UrlTest {
                    interval: 0,
                    tolerance: 100,
                    url: Some("ftp://bad".into()),
                },
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-dup00001".into(),
                name: "DIRECT".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-dup00001".into(),
                name: "HK 01".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-alias001".into(),
                name: "MediaA".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-alias002".into(),
                name: "MediaB".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["JP".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-col00001".into(),
                name: "流媒体".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
        ],
        rules: vec![
            Rule {
                id: "rule-match001".into(),
                condition: "MATCH".into(),
                target: TargetRef::MainGroup,
                modifiers: vec![],
                enabled: true,
                note: None,
            },
            Rule {
                id: "rule-after001".into(),
                condition: "DOMAIN,after.example.com".into(),
                target: TargetRef::Builtin {
                    name: "direct".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
        ],
    };
    let plan = compile(Some(&topology), &overrides);
    let codes = diag_codes(&plan);
    assert!(codes.contains(&diagnostics::ENTITY_ID_INVALID));
    assert!(codes.contains(&diagnostics::ENTITY_ID_DUPLICATE));
    assert!(codes.contains(&diagnostics::POLICY_NAME_EMPTY));
    assert!(codes.contains(&diagnostics::POLICY_NAME_INVALID));
    assert!(codes.contains(&diagnostics::POLICY_NAME_COLLISION));
    assert!(codes.contains(&diagnostics::POLICY_NAME_NODE_COLLISION));
    assert!(codes.contains(&diagnostics::SCHEDULER_PARAMS_INVALID));
    assert!(codes.contains(&diagnostics::CUSTOM_REGEX_INVALID));
    // Overlapping merged groups resolve by priority (top policy wins, lower policy records shadowing).
    assert!(!codes.contains(&diagnostics::ALIAS_CONFLICT));
    let media_b = plan
        .policies
        .iter()
        .find(|p| p.id == "pol-alias002")
        .expect("MediaB summary");
    assert!(media_b.fully_shadowed);
    assert_eq!(media_b.shadowed_bindings.len(), 1);
    assert_eq!(
        media_b.shadowed_bindings[0].shadowed_by_policy_name,
        "MediaA"
    );
    assert!(codes.contains(&diagnostics::RULE_MATCH_NOT_LAST));
    // Builtin target normalized to uppercase.
    assert_eq!(
        plan.compiled_rules[1].line,
        "DOMAIN,after.example.com,DIRECT"
    );
}

#[test]
fn diagnostics_are_unlocalized_in_compile_and_localized_at_boundary() {
    let topology = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![Policy {
            id: "pol-unused01".into(),
            name: "Unused".into(),
            enabled: true,
            egress: Egress::Filter {
                include: vec!["HK".into()],
                exclude: vec![],
                custom_filter: None,
                custom_exclude: None,
            },
            scheduler: Scheduler::Select,
            merged_groups: vec![],
            matched_rules: vec![],
            placements: vec![],
        }],
        rules: vec![],
    };
    let plan = compile(Some(&topology), &overrides);
    let zh = i18n::with_language(Language::ZhCn, || {
        diagnostics::localize_diagnostics(&plan.diagnostics)
    });
    let en = i18n::with_language(Language::EnUs, || {
        diagnostics::localize_diagnostics(&plan.diagnostics)
    });
    assert_eq!(zh[0].code, en[0].code);
    assert_ne!(zh[0].message, en[0].message);
    assert!(en[0].message.contains("not referenced"));
}

#[test]
fn migrate_v1_to_v2_handles_regex_rename_alias_rules_and_persistence() {
    let topology = sample_topology();
    let v1 = LegacyOverrideConfigV1 {
        groups: vec![
            LegacyCustomGroupOverrideV1 {
                id: "legacy-1".into(),
                name: "流媒体".into(),
                group_type: "url-test".into(),
                include_all: true,
                filter: Some("(?i)(HK|JP)".into()),
                exclude_filter: Some("^AD|TEST".into()),
                proxies: vec![],
                url: None,
                interval: Some(0),
                tolerance: None,
                attach_target: Some(LegacyRuleTargetV1::Literal {
                    name: "节点选择".into(),
                }),
                replaces: vec![
                    LegacyGroupRefV1::ProfileGroup {
                        profile_id: "p1".into(),
                        group: "流媒体".into(),
                    },
                    LegacyGroupRefV1::MainGroup,
                ],
                enabled: true,
            },
            LegacyCustomGroupOverrideV1 {
                id: "pol-validid1".into(),
                name: "Odd".into(),
                group_type: "mystery".into(),
                include_all: false,
                filter: None,
                exclude_filter: None,
                proxies: vec!["流媒体".into(), "HK 01".into(), "HK 01".into()],
                url: None,
                interval: None,
                tolerance: Some(50),
                attach_target: Some(LegacyRuleTargetV1::Literal {
                    name: "GhostParent".into(),
                }),
                replaces: vec![],
                enabled: true,
            },
        ],
        rules: vec![
            LegacyCustomRuleOverrideV1 {
                id: "r1".into(),
                condition: "DOMAIN-SUFFIX,netflix.com".into(),
                target: LegacyRuleTargetV1::CustomGroup {
                    group_id: "legacy-1".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: "keep me".into(),
            },
            LegacyCustomRuleOverrideV1 {
                id: "r2".into(),
                condition: "DOMAIN-SUFFIX,gone.example.com".into(),
                target: LegacyRuleTargetV1::Literal {
                    name: "NonExistentGroup".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: "my note".into(),
            },
        ],
    };

    let (v2, mig_diags) = migrate::migrate_v1_to_v2(&v1, &topology);
    assert_eq!(v2.version, OVERRIDES_VERSION_V2);
    // Group 1 renamed & aliased, regex split cleanly to tokens, exclude regex fell back, replaces truncated.
    let p0 = &v2.policies[0];
    assert!(is_valid_policy_id(&p0.id));
    assert_eq!(p0.name, "流媒体（自定义）");
    assert!(matches!(
        &p0.egress,
        Egress::Filter { include, custom_filter, custom_exclude, .. }
            if include == &vec!["HK".to_string(), "JP".to_string()]
                && custom_filter.is_none()
                && custom_exclude.as_deref() == Some("^AD|TEST")
    ));
    assert!(matches!(
        p0.scheduler,
        Scheduler::UrlTest {
            interval: 600,
            tolerance: 150,
            url: None
        }
    ));
    assert_eq!(
        p0.merged_groups,
        vec![
            ProfileGroupRef::ProfileGroup {
                profile_id: "p1".into(),
                group: "流媒体".into()
            },
            ProfileGroupRef::MainGroup,
        ]
    );
    assert_eq!(
        p0.placements,
        vec![Placement {
            parent: GroupTargetRef::MainGroup,
            position: PlacementPosition::First
        }]
    );

    // Group 2 kept valid id, unknown groupType fell back to Select, manual mapped group name -> policy ref & deduped.
    let p1 = &v2.policies[1];
    assert_eq!(p1.id, "pol-validid1");
    assert_eq!(p1.scheduler, Scheduler::Select);
    assert!(p1.placements.is_empty());
    assert!(matches!(
        &p1.egress,
        Egress::Manual { nodes }
            if nodes.len() == 2
                && nodes[0] == NodeRef::Policy { id: p0.id.clone() }
                && nodes[1] == NodeRef::Node { name: "HK 01".into() }
    ));

    // Rule 1 rewritten to migrated policy id; Rule 2 degraded without losing original note.
    assert_eq!(v2.rules[0].target, TargetRef::Policy { id: p0.id.clone() });
    assert_eq!(v2.rules[0].note.as_deref(), Some("keep me"));
    assert!(!v2.rules[1].enabled);
    assert_eq!(v2.rules[1].target, TargetRef::MainGroup);
    assert!(v2.rules[1].note.as_deref().unwrap().contains("my note"));
    assert!(v2.rules[1]
        .note
        .as_deref()
        .unwrap()
        .contains("NonExistentGroup"));

    let codes: Vec<&str> = mig_diags.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&diagnostics::MIGRATION_NAME_RENAMED));
    // All replaces entries are now preserved in merged_groups without truncation.
    assert!(!codes.contains(&diagnostics::MIGRATION_REPLACES_TRUNCATED));
    assert!(codes.contains(&diagnostics::MIGRATION_REGEX_FALLBACK));
    assert!(codes.contains(&diagnostics::MIGRATION_EXCLUDE_INFO_MERGED));
    assert!(codes.contains(&diagnostics::MIGRATION_UNKNOWN_GROUP_TYPE));
    assert!(codes.contains(&diagnostics::MIGRATION_PLACEMENT_DROPPED));
    assert!(codes.contains(&diagnostics::MIGRATION_RULE_TARGET_DEGRADED));
    assert!(codes.contains(&diagnostics::MIGRATION_ID_REGENERATED));

    // Persistence helpers: v1 backup never overwrites, migration report round-trips & deletes, version > 2 rejected.
    let root = std::env::temp_dir().join(format!(
        "vanta-policy-mig-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let paths = AppPaths::resolve(root.clone()).unwrap();
    profile_store::write_v1_backup_if_absent(&paths, "{\"v1\":true}").unwrap();
    profile_store::write_v1_backup_if_absent(&paths, "{\"overwrite\":true}").unwrap();
    assert_eq!(
        std::fs::read_to_string(&paths.overrides_v1_backup_file).unwrap(),
        "{\"v1\":true}"
    );
    profile_store::save_migration_report(&paths, &mig_diags).unwrap();
    assert_eq!(
        profile_store::load_migration_report(&paths).unwrap().len(),
        mig_diags.len()
    );
    profile_store::delete_migration_report(&paths);
    assert!(profile_store::load_migration_report(&paths).is_none());

    std::fs::write(&paths.overrides_file, r#"{"version": 99, "policies": []}"#).unwrap();
    assert!(matches!(
        profile_store::load_global_overrides_disk_outcome(&paths),
        profile_store::OverridesDiskOutcome::UnsupportedVersion(99)
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn priority_order_resolves_overlapping_merged_groups_matched_rules_and_custom_rules() {
    use crate::core::models::ProfileRuleBinding;

    let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "US 01", type: ss, server: 1.1.1.2, port: 443 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "US 01", "DIRECT"]
  - name: "OpenAI"
    type: select
    proxies: ["US 01"]
  - name: "Claude"
    type: select
    proxies: ["US 01"]
rules:
  - DOMAIN-SUFFIX,openai.com,OpenAI
  - DOMAIN-SUFFIX,chatgpt.com,OpenAI
  - DOMAIN-SUFFIX,claude.ai,Claude
  - MATCH,节点选择
"#;
    let composed = compose_sources(
        &[full_source("p1", "机场A", raw)],
        &ComposeOptions::default(),
    )
    .unwrap();

    let mut overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-top00001".into(),
                name: "专线AI".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "US 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "OpenAI".into(),
                }],
                matched_rules: vec![ProfileRuleBinding {
                    condition: "DOMAIN-SUFFIX,claude.ai".into(),
                    modifiers: vec![],
                }],
                placements: vec![],
            },
            Policy {
                id: "pol-low00002".into(),
                name: "常规AI".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![
                    ProfileGroupRef::ProfileGroup {
                        profile_id: "p1".into(),
                        group: "OpenAI".into(),
                    },
                    ProfileGroupRef::ProfileGroup {
                        profile_id: "p1".into(),
                        group: "Claude".into(),
                    },
                ],
                matched_rules: vec![
                    ProfileRuleBinding {
                        condition: "DOMAIN-SUFFIX,openai.com".into(),
                        modifiers: vec![],
                    },
                    ProfileRuleBinding {
                        condition: "DOMAIN-SUFFIX,stale-removed.example".into(),
                        modifiers: vec![],
                    },
                ],
                placements: vec![],
            },
        ],
        rules: vec![
            Rule {
                id: "rule-low00001".into(),
                condition: "DOMAIN-SUFFIX,cursor.sh".into(),
                target: TargetRef::Policy {
                    id: "pol-low00002".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
            Rule {
                id: "rule-top00001".into(),
                condition: "DOMAIN-SUFFIX,cursor.sh".into(),
                target: TargetRef::Policy {
                    id: "pol-top00001".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
        ],
    };

    let plan = compile(Some(&composed.topology), &overrides);
    assert!(!plan.has_errors());
    // Top policy's custom rule emits before lower policy's custom rule even though lower appeared first in overrides.rules.
    assert_eq!(
        plan.compiled_rules[0].line,
        "DOMAIN-SUFFIX,cursor.sh,专线AI"
    );
    assert_eq!(
        plan.compiled_rules[1].line,
        "DOMAIN-SUFFIX,cursor.sh,常规AI"
    );

    // Merged YAML: #1 merged_groups(OpenAI) beats #2 matched_rules(openai.com);
    // #1 matched_rules(claude.ai) beats #2 merged_groups(Claude).
    let merged = merge_config_yaml(Some(&composed), &AppSettings::default(), &overrides).unwrap();
    let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
    let rules: Vec<&str> = parsed["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        rules,
        vec![
            "DOMAIN-SUFFIX,cursor.sh,专线AI",
            "DOMAIN-SUFFIX,cursor.sh,常规AI",
            "DOMAIN-SUFFIX,openai.com,专线AI",
            "DOMAIN-SUFFIX,chatgpt.com,专线AI",
            "DOMAIN-SUFFIX,claude.ai,专线AI",
            "MATCH,节点选择",
        ]
    );

    // Lower policy records shadowed OpenAI, openai.com matched rule & cursor.sh while winning Claude group.
    // Stale matched rule absent from profile is not counted in active `matched_rule_count`.
    let low_summary = plan
        .policies
        .iter()
        .find(|p| p.id == "pol-low00002")
        .unwrap();
    assert!(!low_summary.fully_shadowed);
    assert_eq!(low_summary.matched_rule_count, 0);
    assert_eq!(low_summary.merged_group_targets, vec!["Claude"]);
    assert!(low_summary
        .shadowed_bindings
        .iter()
        .any(|s| s.kind == "mergedGroup"
            && s.label == "OpenAI"
            && s.shadowed_by_policy_name == "专线AI"));
    assert!(low_summary
        .shadowed_bindings
        .iter()
        .any(|s| s.kind == "matchedRule"
            && s.label == "DOMAIN-SUFFIX,openai.com"
            && s.shadowed_by_policy_name == "专线AI"));
    assert!(low_summary
        .shadowed_bindings
        .iter()
        .any(|s| s.kind == "customRule" && s.label == "DOMAIN-SUFFIX,cursor.sh"));

    // Disabling top policy seamlessly lets lower policy take over OpenAI, openai.com and claude.ai.
    overrides.policies[0].enabled = false;
    let plan2 = compile(Some(&composed.topology), &overrides);
    assert!(!plan2.has_errors());
    let low2 = plan2
        .policies
        .iter()
        .find(|p| p.id == "pol-low00002")
        .unwrap();
    assert!(low2.shadowed_bindings.is_empty());
    assert_eq!(low2.matched_rule_count, 1);
    assert_eq!(low2.merged_group_targets, vec!["OpenAI", "Claude"]);
}

#[test]
fn legacy_v2_single_alias_and_placement_deserialize_into_multi_fields() {
    let legacy_json = serde_json::json!({
        "version": 2,
        "policies": [{
            "id": "pol-legacy01",
            "name": "Legacy",
            "enabled": true,
            "egress": { "kind": "filter", "include": ["HK"], "exclude": [] },
            "scheduler": { "kind": "select" },
            "alias": { "kind": "mainGroup" },
            "placement": { "parent": { "kind": "mainGroup" }, "position": { "kind": "first" } }
        }],
        "rules": []
    });
    let parsed: OverrideFileV2 = serde_json::from_value(legacy_json).expect("legacy v2 parses");
    assert_eq!(
        parsed.policies[0].merged_groups,
        vec![ProfileGroupRef::MainGroup]
    );
    assert_eq!(parsed.policies[0].placements.len(), 1);
    assert!(parsed.policies[0].matched_rules.is_empty());

    // Serializing empty arrays must emit explicit JSON arrays matching required TS fields.
    let serialized = serde_json::to_value(&parsed.policies[0]).expect("policy serializes");
    assert_eq!(serialized.get("matchedRules"), Some(&serde_json::json!([])));
}

#[test]
fn placement_cycle_reports_placements_field_and_child_owner_and_invalid_name_not_unused() {
    let topo = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-a0000001".into(),
                name: "PolicyA".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Policy {
                        id: "pol-b0000002".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::Policy {
                        id: "pol-b0000002".into(),
                    },
                    position: PlacementPosition::First,
                }],
            },
            Policy {
                id: "pol-b0000002".into(),
                name: "PolicyB".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
            Policy {
                id: "pol-bad00003".into(),
                name: "DIRECT".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
        ],
        rules: vec![],
    };

    let plan = compile(Some(&topo), &overrides);
    let cycle_diag = plan
        .diagnostics
        .iter()
        .find(|d| d.code == diagnostics::POLICY_CYCLE)
        .expect("cycle diagnostic emitted");
    assert_eq!(cycle_diag.field.as_deref(), Some("placements"));
    assert_eq!(cycle_diag.owner, diagnostics::policy_owner("pol-a0000001"));

    // Invalid-name policy (`DIRECT`) must NOT get a spurious POLICY_UNUSED warning.
    assert!(!plan.diagnostics.iter().any(|d| {
        d.code == diagnostics::POLICY_UNUSED && d.owner == diagnostics::policy_owner("pol-bad00003")
    }));
}

#[test]
fn cross_layer_custom_rule_shadows_higher_policy_matched_rule() {
    let topo = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![
            Policy {
                id: "pol-high0001".into(),
                name: "TopMatched".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![crate::core::models::ProfileRuleBinding {
                    condition: "DOMAIN-SUFFIX,openai.com".into(),
                    modifiers: vec![],
                }],
                placements: vec![],
            },
            Policy {
                id: "pol-low00002".into(),
                name: "LowCustom".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["US".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            },
        ],
        rules: vec![Rule {
            id: "rule-low0001".into(),
            condition: "DOMAIN-SUFFIX,openai.com".into(),
            target: TargetRef::Policy {
                id: "pol-low00002".into(),
            },
            modifiers: vec![],
            enabled: true,
            note: None,
        }],
    };

    let plan = compile(Some(&topo), &overrides);
    let top_summary = plan
        .policies
        .iter()
        .find(|p| p.id == "pol-high0001")
        .unwrap();
    assert!(top_summary.shadowed_bindings.iter().any(|s| {
        s.kind == "matchedRule"
            && s.label == "DOMAIN-SUFFIX,openai.com"
            && s.shadowed_by_policy_name == "LowCustom"
    }));
}

#[test]
fn info_node_filter_matches_shared_ts_contract() {
    assert_eq!(
        filter::INFO_NODE_EXCLUDE_FILTER,
        r"(?i)(剩余|到期|过期|官网|套餐|重置|已用流量|可用流量|总流量|流量统计|流量不足|流量用尽|发放新流量|流量\s*(?:[:：]|\d)|expire|website|official|traffic\s*(?:left|remain|reset|used|limit|stat|[:：]|\d)|(?:left|remain(?:ing)?|used|total)\s*traffic)"
    );
}

#[test]
fn normalize_rule_binding_key_matches_shared_ts_contract() {
    assert_eq!(
        normalize_rule_binding_key(
            "  domain-suffix,Example.COM  ",
            &[" No-Resolve ".into(), "no-resolve".into(), "".into()]
        ),
        "DOMAIN-SUFFIX,Example.COM\x1fno-resolve,no-resolve"
    );
    assert_eq!(normalize_rule_binding_key("MATCH", &[]), "MATCH\x1f");
    assert_eq!(
        normalize_rule_binding_key("IP-CIDR,10.0.0.0/8", &["no-resolve".into()]),
        "IP-CIDR,10.0.0.0/8\x1fno-resolve"
    );
}

#[test]
fn policy_priority_grouping_keeps_trailing_match_last() {
    let topo = sample_topology();
    let policy = |id: &str, name: &str| Policy {
        id: id.into(),
        name: name.into(),
        enabled: true,
        egress: Egress::Filter {
            include: vec!["HK".into()],
            exclude: vec![],
            custom_filter: None,
            custom_exclude: None,
        },
        scheduler: Scheduler::Select,
        merged_groups: vec![],
        matched_rules: vec![],
        placements: vec![],
    };
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![policy("pol-top00001", "Top"), policy("pol-low00002", "Low")],
        rules: vec![
            Rule {
                id: "rule-low00001".into(),
                condition: "DOMAIN-SUFFIX,b.example".into(),
                target: TargetRef::Policy {
                    id: "pol-low00002".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
            Rule {
                id: "rule-ind00002".into(),
                condition: "DOMAIN-SUFFIX,indep.example".into(),
                target: TargetRef::Builtin {
                    name: "DIRECT".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
            Rule {
                id: "rule-mat00003".into(),
                condition: "MATCH".into(),
                target: TargetRef::Policy {
                    id: "pol-top00001".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            },
        ],
    };

    let plan = compile(Some(&topo), &overrides);
    let lines: Vec<&str> = plan
        .compiled_rules
        .iter()
        .map(|rule| rule.line.as_str())
        .collect();
    assert_eq!(
        lines,
        vec![
            "DOMAIN-SUFFIX,b.example,Low",
            "DOMAIN-SUFFIX,indep.example,DIRECT",
            "MATCH,Top",
        ]
    );
    assert!(!plan
        .diagnostics
        .iter()
        .any(|d| d.code == diagnostics::RULE_MATCH_NOT_LAST));
}

#[test]
fn detects_cycle_through_source_dialer_proxy_edge() {
    let raw_a = r#"
proxies:
  - { name: "A1", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "Relay"
    type: select
    proxies: ["A1"]
rules:
  - MATCH,Relay
"#;
    let raw_b = r#"
proxies:
  - { name: "B1", type: ss, server: 2.2.2.2, port: 443 }
"#;
    let dialer = GroupTargetRef::MainGroup;
    let composed = compose_sources(
        &[
            full_source("pa", "Main", raw_a),
            SourceInput {
                profile_id: "pb",
                label: "Landing",
                mode: CompositionSourceMode::NodesOnly,
                raw_yaml: raw_b,
                dialer_proxy: Some(&dialer),
            },
        ],
        &ComposeOptions::default(),
    )
    .unwrap();
    // Primary-preserving attaches `Landing` inside `Relay`, while `Landing`'s nodes dial `Relay`.
    let plan = compile(Some(&composed.topology), &OverrideFileV2::default());
    let cycle = plan
        .diagnostics
        .iter()
        .find(|d| d.code == diagnostics::SOURCE_DIALER_PROXY_CYCLE)
        .unwrap_or_else(|| {
            panic!(
                "expected dialer-proxy cycle diagnostic, got {:?}",
                plan.diagnostics
            )
        });
    assert_eq!(
        cycle.severity,
        crate::core::models::DiagnosticSeverity::Error
    );
}

#[test]
fn detects_proxy_node_dialer_cycle_without_any_policies() {
    let raw = r#"
proxies:
  - { name: "A", type: ss, server: 1.1.1.1, port: 443, dialer-proxy: "B" }
  - { name: "B", type: ss, server: 2.2.2.2, port: 443, dialer-proxy: "A" }
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["A"]
rules:
  - MATCH,PROXY
"#;
    let composed = compose_sources(
        &[full_source("p1", "Main", raw)],
        &ComposeOptions::default(),
    )
    .unwrap();
    assert_eq!(
        composed
            .topology
            .proxy_dialer_proxies
            .get("A")
            .map(String::as_str),
        Some("B")
    );
    assert_eq!(
        composed
            .topology
            .proxy_dialer_proxies
            .get("B")
            .map(String::as_str),
        Some("A")
    );
    let plan = compile(Some(&composed.topology), &OverrideFileV2::default());
    let cycle = plan
        .diagnostics
        .iter()
        .find(|d| d.code == diagnostics::SOURCE_DIALER_PROXY_CYCLE)
        .unwrap_or_else(|| {
            panic!(
                "expected node-to-node dialer cycle diagnostic, got {:?}",
                plan.diagnostics
            )
        });
    assert_eq!(
        cycle.severity,
        crate::core::models::DiagnosticSeverity::Error
    );
    let path = cycle.params.get("cycle").expect("cycle param");
    assert!(
        path.contains('A') && path.contains('B'),
        "cycle path: {path}"
    );
}

#[test]
fn detects_provider_node_dialer_cycle() {
    let raw = r#"
proxies:
  - { name: "A", type: ss, server: 1.1.1.1, port: 443, dialer-proxy: "prov1" }
proxy-providers:
  prov1:
    type: http
    url: https://example.com/sub.yaml
    path: ./prov1.yaml
    override:
      dialer-proxy: "A"
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["A"]
    use: ["prov1"]
rules:
  - MATCH,PROXY
"#;
    let composed = compose_sources(
        &[full_source("p1", "Main", raw)],
        &ComposeOptions::default(),
    )
    .unwrap();
    assert_eq!(
        composed
            .topology
            .proxy_dialer_proxies
            .get("A")
            .map(String::as_str),
        Some("prov1")
    );
    assert_eq!(
        composed
            .topology
            .provider_dialer_proxies
            .get("prov1")
            .map(String::as_str),
        Some("A")
    );
    let plan = compile(Some(&composed.topology), &OverrideFileV2::default());
    let cycle = plan
        .diagnostics
        .iter()
        .find(|d| d.code == diagnostics::SOURCE_DIALER_PROXY_CYCLE)
        .unwrap_or_else(|| {
            panic!(
                "expected provider/node dialer cycle diagnostic, got {:?}",
                plan.diagnostics
            )
        });
    assert_eq!(
        cycle.severity,
        crate::core::models::DiagnosticSeverity::Error
    );
    let path = cycle.params.get("cycle").expect("cycle param");
    assert!(
        path.contains("prov1") && path.contains('A'),
        "cycle path: {path}"
    );
}

#[test]
fn workspace_respects_info_node_filter_toggle() {
    let topology = sample_topology();
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![Policy {
            id: "pol-remain0001".into(),
            name: "Remaining".into(),
            enabled: true,
            egress: Egress::Filter {
                include: vec!["剩余".into()],
                exclude: vec![],
                custom_filter: None,
                custom_exclude: None,
            },
            scheduler: Scheduler::Select,
            merged_groups: vec![],
            matched_rules: vec![],
            placements: vec![],
        }],
        rules: vec![],
    };

    let filtered = build_workspace(&topology, &overrides, None, true);
    assert!(filtered
        .diagnostics
        .iter()
        .any(|diag| diag.code == diagnostics::FILTER_EGRESS_EMPTY));
    assert!(filtered.summaries[0].matched_static_nodes.is_empty());

    let unfiltered = build_workspace(&topology, &overrides, None, false);
    assert!(!unfiltered
        .diagnostics
        .iter()
        .any(|diag| diag.code == diagnostics::FILTER_EGRESS_EMPTY));
    assert_eq!(
        unfiltered.summaries[0].matched_static_nodes,
        vec!["剩余流量：100G".to_string()]
    );
}
