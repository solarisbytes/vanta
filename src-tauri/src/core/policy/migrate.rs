use super::diagnostics;
use super::filter;
use super::{is_builtin_target, is_valid_policy_id, is_valid_rule_id, normalize_builtin_target};
use crate::core::composer::ComposedTopology;
use crate::core::models::{
    CompositionSourceMode, Diagnostic, Egress, GroupTargetRef, LegacyGroupRefV1,
    LegacyOverrideConfigV1, LegacyRuleTargetV1, NodeRef, OverrideFileV2, Placement,
    PlacementPosition, Policy, Rule, Scheduler, SubscriptionGroupRef, TargetRef,
    OVERRIDES_VERSION_V2,
};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const DEFAULT_INTERVAL_SECS: u32 = 600;
const DEFAULT_TOLERANCE_MS: u32 = 150;
const MAX_NAME_CHARS: usize = 128;

fn new_policy_id() -> String {
    format!("pol-{}", Uuid::new_v4().simple())
}

fn new_rule_id() -> String {
    format!("rule-{}", Uuid::new_v4().simple())
}

/// Split a regex into top-level `|` alternation branches, respecting parentheses and `\` escapes.
/// Strips a single outer `(?i)` flag prefix and a single wrapping `(?:...)` or `(...)` group when
/// it spans the entire pattern.
fn split_top_level_alternation(pattern: &str) -> Vec<String> {
    let mut s = pattern.trim();
    loop {
        if let Some(rest) = s.strip_prefix("(?i)") {
            s = rest.trim();
            continue;
        }
        if let Some(inner) = strip_outer_group(s) {
            s = inner.trim();
            continue;
        }
        break;
    }

    let mut branches = Vec::new();
    let mut depth = 0usize;
    let mut escaped = false;
    let mut in_class = false;
    let mut start = 0usize;

    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '(' if !in_class => depth += 1,
            ')' if !in_class => depth = depth.saturating_sub(1),
            '|' if !in_class && depth == 0 => {
                branches.push(s[start..idx].to_string());
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    branches.push(s[start..].to_string());
    branches
}

fn strip_outer_group(s: &str) -> Option<&str> {
    let inner_start = if s.starts_with("(?:") {
        3
    } else if s.starts_with('(') && !s.starts_with("(?") {
        1
    } else {
        return None;
    };
    if !s.ends_with(')') {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    let mut in_class = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '(' if !in_class => depth += 1,
            ')' if !in_class => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return if idx == s.len() - 1 {
                        Some(&s[inner_start..idx])
                    } else {
                        None
                    };
                }
            }
            _ => {}
        }
    }
    None
}

fn is_plain_token(branch: &str) -> bool {
    let trimmed = branch.trim();
    if trimmed.is_empty() {
        return false;
    }
    !trimmed.chars().any(|ch| {
        matches!(
            ch,
            '\\' | '.' | '*' | '+' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
        )
    })
}

/// Try to split a v1 regex into plain tokens; if any branch uses regex syntax, preserve the whole
/// original pattern in `custom`.
fn split_regex_to_tokens(raw: Option<&str>) -> (Vec<String>, Option<String>) {
    let Some(trimmed) = filter::trim_non_empty(raw) else {
        return (Vec::new(), None);
    };
    let branches = split_top_level_alternation(trimmed);
    if !branches.is_empty() && branches.iter().all(|b| is_plain_token(b)) {
        let tokens = filter::normalize_tokens(&branches);
        (tokens, None)
    } else {
        (Vec::new(), Some(trimmed.to_string()))
    }
}

fn map_group_ref(group_ref: &LegacyGroupRefV1) -> SubscriptionGroupRef {
    match group_ref {
        LegacyGroupRefV1::MainGroup => SubscriptionGroupRef::MainGroup,
        LegacyGroupRefV1::ProfileDefault { profile_id } => SubscriptionGroupRef::ProfileDefault {
            profile_id: profile_id.clone(),
        },
        LegacyGroupRefV1::ProfileGroup { profile_id, group } => {
            SubscriptionGroupRef::ProfileGroup {
                profile_id: profile_id.clone(),
                group: group.clone(),
            }
        }
    }
}

/// Reverse-lookup a group name inside the active topology into a structured `SubscriptionGroupRef`.
fn lookup_subscription_group_by_name(
    topology: &ComposedTopology,
    name: &str,
) -> Option<SubscriptionGroupRef> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == topology.main_group {
        return Some(SubscriptionGroupRef::MainGroup);
    }
    let mut source_ids: Vec<&String> = topology.sources.keys().collect();
    source_ids.sort();
    for profile_id in source_ids {
        let source = &topology.sources[profile_id];
        if source.exit_group.as_deref() == Some(trimmed) {
            return Some(SubscriptionGroupRef::ProfileDefault {
                profile_id: source.profile_id.clone(),
            });
        }
        if source.mode == CompositionSourceMode::Full {
            let mut entries: Vec<(&String, &String)> = source.group_map.iter().collect();
            entries.sort_by_key(|(orig, _)| *orig);
            for (original, resolved) in entries {
                if resolved == trimmed || original == trimmed {
                    return Some(SubscriptionGroupRef::ProfileGroup {
                        profile_id: source.profile_id.clone(),
                        group: original.clone(),
                    });
                }
            }
        }
    }
    None
}

fn sanitize_policy_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .replace([',', '\r', '\n'], " ")
        .chars()
        .take(MAX_NAME_CHARS)
        .collect();
    cleaned.trim().to_string()
}

fn allocate_renamed_policy_name(
    original: &str,
    topology: &ComposedTopology,
    used_names: &HashSet<String>,
) -> String {
    let static_nodes: HashSet<&str> = topology.static_nodes.iter().map(String::as_str).collect();
    let is_taken = |candidate: &str| -> bool {
        candidate.is_empty()
            || is_builtin_target(candidate)
            || topology.group_names.contains(candidate)
            || static_nodes.contains(candidate)
            || used_names.contains(candidate)
    };

    let base_raw = format!("{}（自定义）", sanitize_policy_name(original));
    let base: String = base_raw.chars().take(MAX_NAME_CHARS).collect();
    if !is_taken(&base) {
        return base;
    }

    let mut idx = 2usize;
    loop {
        let suffix = format!(" {idx}");
        let max_prefix = MAX_NAME_CHARS.saturating_sub(suffix.chars().count());
        let prefix: String = base.chars().take(max_prefix).collect();
        let candidate = format!("{prefix}{suffix}");
        if !is_taken(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

/// Migrate a legacy v1 `OverrideConfig` into `OverrideFileV2` against the provided target topology.
/// Returns the v2 config and structured unlocalized migration diagnostics.
pub fn migrate_v1_to_v2(
    v1: &LegacyOverrideConfigV1,
    topology: &ComposedTopology,
) -> (OverrideFileV2, Vec<Diagnostic>) {
    let mut diags = Vec::new();

    // Pass 1: allocate valid unique v2 IDs and build v1_id -> v2_id and v1_name -> v2_id tables.
    let mut seen_policy_ids = HashSet::new();
    let mut policy_id_map: HashMap<String, String> = HashMap::new();
    let mut v1_name_to_id: HashMap<String, String> = HashMap::new();
    let mut allocated_policy_ids = Vec::with_capacity(v1.groups.len());

    for group in &v1.groups {
        let new_id = if is_valid_policy_id(&group.id) && seen_policy_ids.insert(group.id.clone()) {
            group.id.clone()
        } else {
            let regenerated = new_policy_id();
            seen_policy_ids.insert(regenerated.clone());
            diags.push(diagnostics::warning(
                diagnostics::MIGRATION_ID_REGENERATED,
                diagnostics::policy_owner(&regenerated),
                Some("id"),
                diagnostics::params(&[("from", group.id.clone()), ("to", regenerated.clone())]),
            ));
            regenerated
        };
        policy_id_map
            .entry(group.id.clone())
            .or_insert_with(|| new_id.clone());
        let trimmed_name = group.name.trim();
        if !trimmed_name.is_empty() {
            v1_name_to_id
                .entry(trimmed_name.to_string())
                .or_insert_with(|| new_id.clone());
        }
        allocated_policy_ids.push(new_id);
    }

    // Pass 2: migrate groups -> policies.
    let mut used_enabled_names = HashSet::new();
    let mut policies = Vec::with_capacity(v1.groups.len());

    for (group, policy_id) in v1.groups.iter().zip(allocated_policy_ids.into_iter()) {
        let orig_name = group.name.trim().to_string();
        let mut merged_groups: Vec<SubscriptionGroupRef> = Vec::new();

        // Detect same-name override of an active subscription group -> rename + merge group.
        let mut final_name = orig_name.clone();
        if group.enabled && topology.group_names.contains(&orig_name) {
            final_name = allocate_renamed_policy_name(&orig_name, topology, &used_enabled_names);
            if let Some(sub_ref) = lookup_subscription_group_by_name(topology, &orig_name) {
                merged_groups.push(sub_ref);
            }
            diags.push(diagnostics::warning(
                diagnostics::MIGRATION_NAME_RENAMED,
                diagnostics::policy_owner(&policy_id),
                Some("name"),
                diagnostics::params(&[("from", orig_name.clone()), ("to", final_name.clone())]),
            ));
        }
        if group.enabled && !final_name.is_empty() {
            used_enabled_names.insert(final_name.clone());
        }

        // Migrate all replaces entries into merged_groups (deduplicated).
        for legacy_ref in &group.replaces {
            let mapped = map_group_ref(legacy_ref);
            if !merged_groups.contains(&mapped) {
                merged_groups.push(mapped);
            }
        }

        // Migrate egress.
        let egress = if group.include_all {
            let (include, custom_filter) = split_regex_to_tokens(group.filter.as_deref());
            if custom_filter.is_some() {
                diags.push(diagnostics::warning(
                    diagnostics::MIGRATION_REGEX_FALLBACK,
                    diagnostics::policy_owner(&policy_id),
                    Some("egress.customFilter"),
                    diagnostics::params(&[("name", final_name.clone())]),
                ));
            }
            let (exclude, custom_exclude) = split_regex_to_tokens(group.exclude_filter.as_deref());
            if custom_exclude.is_some() {
                diags.push(diagnostics::warning(
                    diagnostics::MIGRATION_REGEX_FALLBACK,
                    diagnostics::policy_owner(&policy_id),
                    Some("egress.customExclude"),
                    diagnostics::params(&[("name", final_name.clone())]),
                ));
            }
            if filter::trim_non_empty(group.exclude_filter.as_deref()).is_some() {
                diags.push(diagnostics::warning(
                    diagnostics::MIGRATION_EXCLUDE_INFO_MERGED,
                    diagnostics::policy_owner(&policy_id),
                    Some("egress.exclude"),
                    diagnostics::params(&[("name", final_name.clone())]),
                ));
            }
            Egress::Filter {
                include,
                exclude,
                custom_filter,
                custom_exclude,
            }
        } else {
            let mut nodes = Vec::new();
            let mut seen = HashSet::new();
            for proxy_name in &group.proxies {
                let trimmed = proxy_name.trim();
                if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
                    continue;
                }
                if let Some(target_pid) = v1_name_to_id.get(trimmed) {
                    nodes.push(NodeRef::Policy {
                        id: target_pid.clone(),
                    });
                } else {
                    nodes.push(NodeRef::Node {
                        name: trimmed.to_string(),
                    });
                }
            }
            Egress::Manual { nodes }
        };

        // Migrate scheduler.
        let url = filter::trim_non_empty(group.url.as_deref()).map(str::to_string);
        let interval = group
            .interval
            .filter(|v| *v > 0)
            .unwrap_or(DEFAULT_INTERVAL_SECS);
        let tolerance = group.tolerance.unwrap_or(DEFAULT_TOLERANCE_MS);
        let scheduler = match group.group_type.trim() {
            "select" => Scheduler::Select,
            "url-test" => Scheduler::UrlTest {
                interval,
                tolerance,
                url,
            },
            "fallback" => Scheduler::Fallback { interval, url },
            "load-balance" => Scheduler::LoadBalance { interval, url },
            other => {
                diags.push(diagnostics::warning(
                    diagnostics::MIGRATION_UNKNOWN_GROUP_TYPE,
                    diagnostics::policy_owner(&policy_id),
                    Some("scheduler"),
                    diagnostics::params(&[
                        ("name", final_name.clone()),
                        ("groupType", other.to_string()),
                    ]),
                ));
                Scheduler::Select
            }
        };

        // Migrate attachTarget -> placement (position: first).
        let placement = group.attach_target.as_ref().and_then(|attach| {
            let resolved_parent = match attach {
                LegacyRuleTargetV1::CustomGroup { group_id } => policy_id_map
                    .get(group_id)
                    .map(|id| GroupTargetRef::Policy { id: id.clone() }),
                LegacyRuleTargetV1::MainGroup => Some(GroupTargetRef::MainGroup),
                LegacyRuleTargetV1::ProfileDefault { profile_id } => {
                    Some(GroupTargetRef::ProfileDefault {
                        profile_id: profile_id.clone(),
                    })
                }
                LegacyRuleTargetV1::ProfileGroup { profile_id, group } => {
                    Some(GroupTargetRef::ProfileGroup {
                        profile_id: profile_id.clone(),
                        group: group.clone(),
                    })
                }
                LegacyRuleTargetV1::Literal { name } => {
                    let trimmed = name.trim();
                    if let Some(pid) = v1_name_to_id.get(trimmed) {
                        Some(GroupTargetRef::Policy { id: pid.clone() })
                    } else {
                        lookup_subscription_group_by_name(topology, trimmed).map(Into::into)
                    }
                }
                LegacyRuleTargetV1::Builtin { .. } => None,
            };

            if resolved_parent.is_none() {
                let raw_target = match attach {
                    LegacyRuleTargetV1::Literal { name } => name.clone(),
                    LegacyRuleTargetV1::Builtin { target } => target.clone(),
                    LegacyRuleTargetV1::CustomGroup { group_id } => group_id.clone(),
                    _ => String::new(),
                };
                diags.push(diagnostics::warning(
                    diagnostics::MIGRATION_PLACEMENT_DROPPED,
                    diagnostics::policy_owner(&policy_id),
                    Some("placements"),
                    diagnostics::params(&[("name", final_name.clone()), ("target", raw_target)]),
                ));
            }

            resolved_parent.map(|parent| Placement {
                parent,
                position: PlacementPosition::First,
            })
        });

        policies.push(Policy {
            id: policy_id,
            name: final_name,
            enabled: group.enabled,
            egress,
            scheduler,
            merged_groups,
            matched_rules: Vec::new(),
            placements: placement.into_iter().collect(),
        });
    }

    // Pass 3: migrate rules.
    let mut seen_rule_ids = HashSet::new();
    let mut rules = Vec::with_capacity(v1.rules.len());
    for rule in &v1.rules {
        let rule_id = if is_valid_rule_id(&rule.id) && seen_rule_ids.insert(rule.id.clone()) {
            rule.id.clone()
        } else {
            let regenerated = new_rule_id();
            seen_rule_ids.insert(regenerated.clone());
            diags.push(diagnostics::warning(
                diagnostics::MIGRATION_ID_REGENERATED,
                diagnostics::rule_owner(&regenerated),
                Some("id"),
                diagnostics::params(&[("from", rule.id.clone()), ("to", regenerated.clone())]),
            ));
            regenerated
        };

        let mut enabled = rule.enabled;
        let mut note = filter::trim_non_empty(Some(rule.note.as_str())).map(str::to_string);

        let target = match &rule.target {
            LegacyRuleTargetV1::CustomGroup { group_id } => {
                if let Some(pid) = policy_id_map.get(group_id) {
                    TargetRef::Policy { id: pid.clone() }
                } else {
                    degrade_rule_target(
                        &rule_id,
                        &rule.condition,
                        group_id,
                        &mut enabled,
                        &mut note,
                        &mut diags,
                    )
                }
            }
            LegacyRuleTargetV1::MainGroup => TargetRef::MainGroup,
            LegacyRuleTargetV1::ProfileDefault { profile_id } => TargetRef::ProfileDefault {
                profile_id: profile_id.clone(),
            },
            LegacyRuleTargetV1::ProfileGroup { profile_id, group } => TargetRef::ProfileGroup {
                profile_id: profile_id.clone(),
                group: group.clone(),
            },
            LegacyRuleTargetV1::Builtin { target } => {
                if let Some(canonical) = normalize_builtin_target(target) {
                    TargetRef::Builtin { name: canonical }
                } else {
                    degrade_rule_target(
                        &rule_id,
                        &rule.condition,
                        target,
                        &mut enabled,
                        &mut note,
                        &mut diags,
                    )
                }
            }
            LegacyRuleTargetV1::Literal { name } => {
                let trimmed = name.trim();
                if let Some(pid) = v1_name_to_id.get(trimmed) {
                    TargetRef::Policy { id: pid.clone() }
                } else if let Some(canonical) = normalize_builtin_target(trimmed) {
                    TargetRef::Builtin { name: canonical }
                } else if let Some(sub_ref) = lookup_subscription_group_by_name(topology, trimmed) {
                    GroupTargetRef::from(sub_ref).into()
                } else {
                    degrade_rule_target(
                        &rule_id,
                        &rule.condition,
                        trimmed,
                        &mut enabled,
                        &mut note,
                        &mut diags,
                    )
                }
            }
        };

        rules.push(Rule {
            id: rule_id,
            condition: rule.condition.clone(),
            target,
            modifiers: rule.modifiers.clone(),
            enabled,
            note,
        });
    }

    (
        OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies,
            rules,
        },
        diags,
    )
}

fn degrade_rule_target(
    rule_id: &str,
    condition: &str,
    original_target: &str,
    enabled: &mut bool,
    note: &mut Option<String>,
    diags: &mut Vec<Diagnostic>,
) -> TargetRef {
    *enabled = false;
    let suffix = format!("[{original_target}]");
    *note = match note.take() {
        Some(existing) if !existing.is_empty() => Some(format!("{existing} {suffix}")),
        _ => Some(suffix),
    };
    diags.push(diagnostics::warning(
        diagnostics::MIGRATION_RULE_TARGET_DEGRADED,
        diagnostics::rule_owner(rule_id),
        Some("target"),
        diagnostics::params(&[
            ("condition", condition.trim().to_string()),
            ("target", original_target.to_string()),
        ]),
    ));
    TargetRef::MainGroup
}
