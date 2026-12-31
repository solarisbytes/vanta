//! Single pure policy compiler, diagnostics, filter evaluation, and v1->v2 migration.
//!
//! `compile_with_info_node_filter()` performs no disk I/O and no localization. Structured `Diagnostic`
//! entries carry `code + owner + field + params`; IPC boundaries translate them
//! into `LocalizedDiagnostic` using the active `UiState::language`.

pub mod diagnostics;
pub mod filter;
pub mod migrate;
#[cfg(test)]
mod tests;

use crate::core::composer::{split_top_level_fields, ComposedTopology, SourceSymbols};
use crate::core::models::{
    CompiledPolicySummary, Diagnostic, DiagnosticSeverity, Egress, GroupTargetRef, InspectedGroup,
    InspectedSource, NodeRef, OverrideFileV2, PlacementPosition, Policy, PolicyTopology,
    PolicyWorkspace, ProfileGroupRef, Scheduler, ShadowedBinding, TargetRef, BUILTIN_RULE_TARGETS,
};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

const MAX_POLICY_NAME_CHARS: usize = 128;

fn policy_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^pol-[A-Za-z0-9_-]{8,64}$").expect("valid policy id regex"))
}

fn rule_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^rule-[A-Za-z0-9_-]{8,64}$").expect("valid rule id regex"))
}

pub fn is_valid_policy_id(id: &str) -> bool {
    policy_id_regex().is_match(id)
}

pub fn is_valid_rule_id(id: &str) -> bool {
    rule_id_regex().is_match(id)
}

pub fn is_builtin_target(name: &str) -> bool {
    let trimmed = name.trim();
    BUILTIN_RULE_TARGETS
        .iter()
        .any(|b| b.eq_ignore_ascii_case(trimmed))
}

fn normalize_builtin_target(name: &str) -> Option<String> {
    let trimmed = name.trim();
    BUILTIN_RULE_TARGETS
        .iter()
        .find(|b| b.eq_ignore_ascii_case(trimmed))
        .map(|b| (*b).to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledRule {
    pub id: String,
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledPolicyGroup {
    pub name: String,
    pub group_type: String,
    pub proxies: Vec<String>,
    pub use_providers: Vec<String>,
    pub filter: Option<String>,
    pub exclude_filter: Option<String>,
    pub url: Option<String>,
    pub interval: Option<u32>,
    pub tolerance: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledPlacement {
    pub policy_name: String,
    pub parent_group_name: String,
    pub position: PlacementPosition,
}

#[derive(Debug, Clone)]
pub struct CompiledPolicyPlan {
    pub groups: Vec<CompiledPolicyGroup>,
    pub placements: Vec<CompiledPlacement>,
    /// Original resolved profile target name -> winning policy name (rewrites profile rules).
    pub target_rewrites: HashMap<String, String>,
    /// Normalized profile rule binding key -> winning policy name (takes precedence over `target_rewrites`).
    pub rule_rewrites: HashMap<String, String>,
    pub compiled_rules: Vec<CompiledRule>,
    pub policies: Vec<CompiledPolicySummary>,
    pub diagnostics: Vec<Diagnostic>,
    #[allow(dead_code)]
    pub group_names: HashSet<String>,
    #[allow(dead_code)]
    pub valid_targets: HashSet<String>,
}

impl CompiledPolicyPlan {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error)
    }
}

/// Canonical key for matching a rule condition + modifiers pair.
/// Uppercases the rule type while preserving payload case (regex/process paths can be case-sensitive).
pub fn normalize_rule_binding_key(condition: &str, modifiers: &[String]) -> String {
    let trimmed = condition.trim();
    let normalized_condition = match trimmed.find(',') {
        Some(idx) => {
            let rule_type = trimmed[..idx].trim().to_ascii_uppercase();
            let payload = trimmed[idx + 1..].trim();
            format!("{rule_type},{payload}")
        }
        None => trimmed.to_ascii_uppercase(),
    };
    let norm_mods: Vec<String> = modifiers
        .iter()
        .map(|m| m.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .collect();
    format!("{normalized_condition}\x1f{}", norm_mods.join(","))
}

/// Render one final Mihomo rule line from its three structured parts.
pub fn render_rule_line(condition: &str, resolved_target: &str, modifiers: &[String]) -> String {
    let mut out = format!("{},{}", condition.trim(), resolved_target.trim());
    for modifier in modifiers {
        let trimmed = modifier.trim();
        if !trimmed.is_empty() {
            out.push(',');
            out.push_str(trimmed);
        }
    }
    out
}

pub(crate) fn is_match_condition(condition: &str) -> bool {
    let first = split_top_level_fields(condition.trim())
        .into_iter()
        .next()
        .unwrap_or_default();
    let upper = first.trim().to_ascii_uppercase();
    upper == "MATCH" || upper == "FINAL"
}

fn is_sub_rule_condition(condition: &str) -> bool {
    let first = condition
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_uppercase();
    if first == "SUB-RULE" {
        return true;
    }
    if matches!(first.as_str(), "AND" | "OR" | "NOT") {
        let compact: String = condition
            .chars()
            .filter(|ch| !ch.is_ascii_whitespace())
            .map(|ch| ch.to_ascii_uppercase())
            .collect();
        return compact.contains("(SUB-RULE,") || compact.contains(",SUB-RULE,");
    }
    false
}

fn resolve_profile_group(
    topology: &ComposedTopology,
    profile_id: &str,
    group: &str,
) -> Option<String> {
    let source = topology.sources.get(profile_id)?;
    if source.mode != crate::core::models::CompositionSourceMode::Full {
        return None;
    }
    source.group_map.get(group.trim()).cloned()
}

fn resolve_profile_default(topology: &ComposedTopology, profile_id: &str) -> Option<String> {
    let source = topology.sources.get(profile_id)?;
    Some(
        source
            .exit_group
            .clone()
            .unwrap_or_else(|| topology.main_group.clone()),
    )
}

fn resolve_profile_group_ref(
    topology: &ComposedTopology,
    group_ref: &ProfileGroupRef,
) -> Option<String> {
    match group_ref {
        ProfileGroupRef::MainGroup => {
            if topology.main_group.trim().is_empty() {
                None
            } else {
                Some(topology.main_group.clone())
            }
        }
        ProfileGroupRef::ProfileDefault { profile_id } => {
            resolve_profile_default(topology, profile_id)
        }
        ProfileGroupRef::ProfileGroup { profile_id, group } => {
            resolve_profile_group(topology, profile_id, group)
        }
    }
}

fn describe_profile_ref(group_ref: &ProfileGroupRef) -> String {
    match group_ref {
        ProfileGroupRef::MainGroup => "mainGroup".to_string(),
        ProfileGroupRef::ProfileDefault { profile_id } => format!("{profile_id} (default)"),
        ProfileGroupRef::ProfileGroup { profile_id, group } => format!("{profile_id}:{group}"),
    }
}

fn describe_group_target_ref(group_ref: &GroupTargetRef) -> String {
    match group_ref {
        GroupTargetRef::Policy { id } => id.clone(),
        GroupTargetRef::MainGroup => "mainGroup".to_string(),
        GroupTargetRef::ProfileDefault { profile_id } => format!("{profile_id} (default)"),
        GroupTargetRef::ProfileGroup { profile_id, group } => format!("{profile_id}:{group}"),
    }
}

fn describe_target_ref(target: &TargetRef) -> String {
    match target {
        TargetRef::Policy { id } => id.clone(),
        TargetRef::MainGroup => "mainGroup".to_string(),
        TargetRef::ProfileDefault { profile_id } => format!("{profile_id} (default)"),
        TargetRef::ProfileGroup { profile_id, group } => format!("{profile_id}:{group}"),
        TargetRef::Builtin { name } => name.clone(),
    }
}

type ValidatedScheduler = (String, Option<String>, Option<u32>, Option<u32>);

fn validate_scheduler(scheduler: &Scheduler) -> Result<ValidatedScheduler, String> {
    match scheduler {
        Scheduler::Select => Ok(("select".to_string(), None, None, None)),
        Scheduler::UrlTest {
            interval,
            tolerance,
            url,
        } => {
            if *interval == 0 {
                return Err("interval must be > 0".to_string());
            }
            let validated_url = validate_optional_http_url(url.as_deref())?;
            Ok((
                "url-test".to_string(),
                validated_url,
                Some(*interval),
                Some(*tolerance),
            ))
        }
        Scheduler::Fallback { interval, url } => {
            if *interval == 0 {
                return Err("interval must be > 0".to_string());
            }
            let validated_url = validate_optional_http_url(url.as_deref())?;
            Ok(("fallback".to_string(), validated_url, Some(*interval), None))
        }
        Scheduler::LoadBalance { interval, url } => {
            if *interval == 0 {
                return Err("interval must be > 0".to_string());
            }
            let validated_url = validate_optional_http_url(url.as_deref())?;
            Ok((
                "load-balance".to_string(),
                validated_url,
                Some(*interval),
                None,
            ))
        }
    }
}

fn validate_optional_http_url(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(trimmed) = filter::trim_non_empty(raw) else {
        return Ok(None);
    };
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("invalid url: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("url must use http:// or https://".to_string());
    }
    Ok(Some(trimmed.to_string()))
}

fn validate_ids(overrides: &OverrideFileV2, diags: &mut Vec<Diagnostic>) {
    let mut seen_policy_ids = HashSet::new();
    for policy in &overrides.policies {
        if !is_valid_policy_id(&policy.id) {
            diags.push(diagnostics::error(
                diagnostics::ENTITY_ID_INVALID,
                diagnostics::policy_owner(&policy.id),
                Some("id"),
                diagnostics::params(&[("id", policy.id.clone())]),
            ));
        }
        if !seen_policy_ids.insert(policy.id.clone()) {
            diags.push(diagnostics::error(
                diagnostics::ENTITY_ID_DUPLICATE,
                diagnostics::policy_owner(&policy.id),
                Some("id"),
                diagnostics::params(&[("id", policy.id.clone())]),
            ));
        }
    }

    let mut seen_rule_ids = HashSet::new();
    for rule in &overrides.rules {
        if !is_valid_rule_id(&rule.id) {
            diags.push(diagnostics::error(
                diagnostics::ENTITY_ID_INVALID,
                diagnostics::rule_owner(&rule.id),
                Some("id"),
                diagnostics::params(&[("id", rule.id.clone())]),
            ));
        }
        if !seen_rule_ids.insert(rule.id.clone()) {
            diags.push(diagnostics::error(
                diagnostics::ENTITY_ID_DUPLICATE,
                diagnostics::rule_owner(&rule.id),
                Some("id"),
                diagnostics::params(&[("id", rule.id.clone())]),
            ));
        }
    }
}

/// Compile v2 overrides against a composed topology. Pure function: no I/O, no localization.
#[cfg(test)]
pub fn compile(
    topology: Option<&ComposedTopology>,
    overrides: &OverrideFileV2,
) -> CompiledPolicyPlan {
    compile_with_info_node_filter(topology, overrides, true)
}

pub fn compile_with_info_node_filter(
    topology: Option<&ComposedTopology>,
    overrides: &OverrideFileV2,
    exclude_info_nodes: bool,
) -> CompiledPolicyPlan {
    let base = ComposedTopology::from_base_yaml();
    let topology = topology.unwrap_or(&base);
    let static_node_set: HashSet<&str> = topology.static_nodes.iter().map(String::as_str).collect();

    let mut group_names = topology.group_names.clone();
    let mut valid_targets = topology.valid_targets.clone();
    let mut diags: Vec<Diagnostic> = topology.source_diagnostics.clone();

    validate_ids(overrides, &mut diags);

    let mut policy_name_by_id: HashMap<String, String> = HashMap::new();
    let mut policy_by_id: HashMap<String, &Policy> = HashMap::new();
    let mut disabled_policy_ids: HashSet<String> = HashSet::new();
    let mut enabled_policies: Vec<&Policy> = Vec::new();
    let mut seen_enabled_names: HashSet<String> = HashSet::new();

    for policy in &overrides.policies {
        policy_by_id.entry(policy.id.clone()).or_insert(policy);
        if !policy.enabled {
            disabled_policy_ids.insert(policy.id.clone());
            continue;
        }
        let trimmed = policy.name.trim();
        if trimmed.is_empty() {
            diags.push(diagnostics::error(
                diagnostics::POLICY_NAME_EMPTY,
                diagnostics::policy_owner(&policy.id),
                Some("name"),
                BTreeMap::new(),
            ));
            continue;
        }
        let char_count = trimmed.chars().count();
        if char_count > MAX_POLICY_NAME_CHARS
            || trimmed.contains([',', '\r', '\n'])
            || is_builtin_target(trimmed)
        {
            diags.push(diagnostics::error(
                diagnostics::POLICY_NAME_INVALID,
                diagnostics::policy_owner(&policy.id),
                Some("name"),
                diagnostics::params(&[("name", trimmed.to_string())]),
            ));
        } else if !seen_enabled_names.insert(trimmed.to_string()) {
            diags.push(diagnostics::error(
                diagnostics::POLICY_NAME_DUPLICATE,
                diagnostics::policy_owner(&policy.id),
                Some("name"),
                diagnostics::params(&[("name", trimmed.to_string())]),
            ));
        } else if topology.group_names.contains(trimmed) {
            diags.push(diagnostics::error(
                diagnostics::POLICY_NAME_COLLISION,
                diagnostics::policy_owner(&policy.id),
                Some("name"),
                diagnostics::params(&[("name", trimmed.to_string())]),
            ));
        } else if static_node_set.contains(trimmed) {
            diags.push(diagnostics::error(
                diagnostics::POLICY_NAME_NODE_COLLISION,
                diagnostics::policy_owner(&policy.id),
                Some("name"),
                diagnostics::params(&[("name", trimmed.to_string())]),
            ));
        } else {
            policy_name_by_id.insert(policy.id.clone(), trimmed.to_string());
            group_names.insert(trimmed.to_string());
            valid_targets.insert(trimmed.to_string());
            enabled_policies.push(policy);
        }
    }

    // Step 3: Resolve matched single profile rules and merged profile groups in a
    // single top-to-bottom pass over enabled policies (strict First-Match-Wins; no priority inversion).
    let available_profile_rule_keys: HashSet<String> = topology
        .profile_rules_by_target
        .values()
        .flatten()
        .map(|entry| normalize_rule_binding_key(&entry.condition, &entry.modifiers))
        .collect();
    let mut target_rewrites: HashMap<String, String> = HashMap::new();
    let mut rule_rewrites: HashMap<String, String> = HashMap::new();
    let mut group_owner_by_target: HashMap<String, (String, String)> = HashMap::new();
    let mut rule_owner_by_key: HashMap<String, (String, String)> = HashMap::new();
    let mut merged_targets_by_policy_id: HashMap<String, Vec<String>> = HashMap::new();
    let mut matched_rule_count_by_policy_id: HashMap<String, usize> = HashMap::new();
    let mut active_matched_bindings_by_policy_id: HashMap<String, Vec<(String, String, bool)>> =
        HashMap::new();
    let mut shadowed_by_policy_id: HashMap<String, Vec<ShadowedBinding>> = HashMap::new();

    for policy in &enabled_policies {
        let policy_name = policy_name_by_id
            .get(&policy.id)
            .cloned()
            .unwrap_or_else(|| policy.name.trim().to_string());

        // Single-rule bindings within this policy are evaluated before group merges of the same policy.
        let mut seen_rules_in_policy = HashSet::new();
        for binding in &policy.matched_rules {
            let condition = binding.condition.trim();
            if condition.is_empty()
                || condition.starts_with('#')
                || is_sub_rule_condition(condition)
            {
                diags.push(diagnostics::error(
                    diagnostics::RULE_CONDITION_INVALID,
                    diagnostics::policy_owner(&policy.id),
                    Some("matchedRules"),
                    diagnostics::params(&[("condition", condition.to_string())]),
                ));
                continue;
            }
            let key = normalize_rule_binding_key(condition, &binding.modifiers);
            if !seen_rules_in_policy.insert(key.clone()) {
                continue;
            }
            if let Some((winner_id, winner_name)) = rule_owner_by_key.get(&key) {
                if winner_id != &policy.id {
                    shadowed_by_policy_id
                        .entry(policy.id.clone())
                        .or_default()
                        .push(ShadowedBinding {
                            kind: "matchedRule".to_string(),
                            label: condition.to_string(),
                            shadowed_by_policy_id: winner_id.clone(),
                            shadowed_by_policy_name: winner_name.clone(),
                        });
                }
                continue;
            }
            rule_owner_by_key.insert(key.clone(), (policy.id.clone(), policy_name.clone()));
            rule_rewrites.insert(key.clone(), policy_name.clone());
            // Only count rules that still exist in the active profile topology.
            let in_active_topology = available_profile_rule_keys.contains(&key);
            if in_active_topology {
                *matched_rule_count_by_policy_id
                    .entry(policy.id.clone())
                    .or_insert(0) += 1;
            }
            active_matched_bindings_by_policy_id
                .entry(policy.id.clone())
                .or_default()
                .push((key, condition.to_string(), in_active_topology));
        }

        let mut seen_groups_in_policy = HashSet::new();
        for group_ref in &policy.merged_groups {
            match resolve_profile_group_ref(topology, group_ref) {
                Some(target) if topology.group_names.contains(&target) => {
                    if !seen_groups_in_policy.insert(target.clone()) {
                        continue;
                    }
                    if let Some((winner_id, winner_name)) = group_owner_by_target.get(&target) {
                        if winner_id != &policy.id {
                            shadowed_by_policy_id
                                .entry(policy.id.clone())
                                .or_default()
                                .push(ShadowedBinding {
                                    kind: "mergedGroup".to_string(),
                                    label: target,
                                    shadowed_by_policy_id: winner_id.clone(),
                                    shadowed_by_policy_name: winner_name.clone(),
                                });
                        }
                        continue;
                    }
                    group_owner_by_target
                        .insert(target.clone(), (policy.id.clone(), policy_name.clone()));
                    target_rewrites.insert(target.clone(), policy_name.clone());
                    // Claim every profile rule belonging to this group so lower-priority
                    // policies' `matched_rules` targeting them are shadowed cleanly.
                    if let Some(entries) = topology.profile_rules_by_target.get(&target) {
                        for entry in entries {
                            let key =
                                normalize_rule_binding_key(&entry.condition, &entry.modifiers);
                            rule_owner_by_key
                                .entry(key)
                                .or_insert_with(|| (policy.id.clone(), policy_name.clone()));
                        }
                    }
                    merged_targets_by_policy_id
                        .entry(policy.id.clone())
                        .or_default()
                        .push(target);
                }
                _ => {
                    diags.push(diagnostics::error(
                        diagnostics::ALIAS_TARGET_MISSING,
                        diagnostics::policy_owner(&policy.id),
                        Some("mergedGroups"),
                        diagnostics::params(&[("target", describe_profile_ref(group_ref))]),
                    ));
                }
            }
        }
    }

    // Step 4: Resolve egress & scheduler (enabled policies only)
    let mut compiled_groups: Vec<CompiledPolicyGroup> = Vec::new();
    let mut group_index_by_policy_id: HashMap<String, usize> = HashMap::new();
    let mut matched_nodes_by_policy_id: HashMap<String, Vec<String>> = HashMap::new();
    let mut manual_policy_members: HashMap<String, Vec<String>> = HashMap::new();
    let mut policies_with_disabled_ref: HashSet<String> = HashSet::new();
    let mut manual_referenced_by: HashMap<String, Vec<String>> = HashMap::new();

    for policy in &enabled_policies {
        let policy_name = policy_name_by_id
            .get(&policy.id)
            .cloned()
            .unwrap_or_else(|| policy.name.trim().to_string());

        let (group_type, url, interval, tolerance) = match validate_scheduler(&policy.scheduler) {
            Ok(tuple) => tuple,
            Err(reason) => {
                diags.push(diagnostics::error(
                    diagnostics::SCHEDULER_PARAMS_INVALID,
                    diagnostics::policy_owner(&policy.id),
                    Some("scheduler"),
                    diagnostics::params(&[("reason", reason)]),
                ));
                ("select".to_string(), None, None, None)
            }
        };

        let (proxies, use_providers, filter_re, exclude_filter_re) = match &policy.egress {
            Egress::Filter {
                include,
                exclude,
                custom_filter,
                custom_exclude,
            } => match filter::evaluate_filter_egress(
                &topology.static_nodes,
                include,
                exclude,
                custom_filter.as_deref(),
                custom_exclude.as_deref(),
                exclude_info_nodes,
            ) {
                Ok(evaluated) => {
                    let use_providers = topology.proxy_provider_keys.clone();
                    if evaluated.matched_static_nodes.is_empty() && use_providers.is_empty() {
                        diags.push(diagnostics::error(
                            diagnostics::FILTER_EGRESS_EMPTY,
                            diagnostics::policy_owner(&policy.id),
                            Some("egress.include"),
                            BTreeMap::new(),
                        ));
                    }
                    let (f, ef) = if use_providers.is_empty() {
                        (None, None)
                    } else {
                        let exclude_filter = evaluated.provider_exclude_filter;
                        (
                            evaluated.provider_filter,
                            (!exclude_filter.is_empty()).then_some(exclude_filter),
                        )
                    };
                    (evaluated.matched_static_nodes, use_providers, f, ef)
                }
                Err(err) => {
                    diags.push(diagnostics::error(
                        diagnostics::CUSTOM_REGEX_INVALID,
                        diagnostics::policy_owner(&policy.id),
                        Some(err.field),
                        diagnostics::params(&[("reason", err.reason)]),
                    ));
                    (Vec::new(), Vec::new(), None, None)
                }
            },
            Egress::Manual { nodes } => {
                let mut resolved_proxies = Vec::new();
                let mut seen = HashSet::new();
                let mut child_policy_ids = Vec::new();

                for node_ref in nodes {
                    match node_ref {
                        NodeRef::Node { name } => {
                            let trimmed = name.trim();
                            if trimmed.is_empty() || !static_node_set.contains(trimmed) {
                                // Empirically confirmed via `mihomo -t`: explicit provider node
                                // names in `proxies:` are rejected even with loaded providers.
                                diags.push(diagnostics::error(
                                    diagnostics::NODE_REF_MISSING,
                                    diagnostics::policy_owner(&policy.id),
                                    Some("egress.nodes"),
                                    diagnostics::params(&[("name", trimmed.to_string())]),
                                ));
                                continue;
                            }
                            if seen.insert(trimmed.to_string()) {
                                resolved_proxies.push(trimmed.to_string());
                            }
                        }
                        NodeRef::Policy { id } => {
                            if id == &policy.id {
                                diags.push(diagnostics::error(
                                    diagnostics::POLICY_CYCLE,
                                    diagnostics::policy_owner(&policy.id),
                                    Some("egress.nodes"),
                                    diagnostics::params(&[(
                                        "cycle",
                                        format!("{policy_name} -> {policy_name}"),
                                    )]),
                                ));
                                continue;
                            }
                            if disabled_policy_ids.contains(id) {
                                let disabled_name = policy_by_id
                                    .get(id)
                                    .map(|p| p.name.trim().to_string())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| id.clone());
                                diags.push(diagnostics::warning(
                                    diagnostics::POLICY_DISABLED_REFERENCED,
                                    diagnostics::policy_owner(&policy.id),
                                    Some("egress.nodes"),
                                    diagnostics::params(&[("name", disabled_name)]),
                                ));
                                policies_with_disabled_ref.insert(policy.id.clone());
                                continue;
                            }
                            match policy_name_by_id.get(id) {
                                Some(child_name) => {
                                    child_policy_ids.push(id.clone());
                                    manual_referenced_by
                                        .entry(id.clone())
                                        .or_default()
                                        .push(policy.id.clone());
                                    if seen.insert(child_name.clone()) {
                                        resolved_proxies.push(child_name.clone());
                                    }
                                }
                                None => {
                                    diags.push(diagnostics::error(
                                        diagnostics::NODE_REF_MISSING,
                                        diagnostics::policy_owner(&policy.id),
                                        Some("egress.nodes"),
                                        diagnostics::params(&[("name", id.clone())]),
                                    ));
                                }
                            }
                        }
                    }
                }

                if resolved_proxies.is_empty() {
                    diags.push(diagnostics::error(
                        diagnostics::MANUAL_EGRESS_EMPTY,
                        diagnostics::policy_owner(&policy.id),
                        Some("egress.nodes"),
                        BTreeMap::new(),
                    ));
                }

                if !child_policy_ids.is_empty() {
                    manual_policy_members.insert(policy.id.clone(), child_policy_ids);
                }

                (resolved_proxies, Vec::new(), None, None)
            }
        };

        matched_nodes_by_policy_id.insert(policy.id.clone(), proxies.clone());
        let idx = compiled_groups.len();
        group_index_by_policy_id.insert(policy.id.clone(), idx);
        compiled_groups.push(CompiledPolicyGroup {
            name: policy_name,
            group_type,
            proxies,
            use_providers,
            filter: filter_re,
            exclude_filter: exclude_filter_re,
            url,
            interval,
            tolerance,
        });
    }

    // Step 5: Resolve placements (enabled policies only, multi-parent supported)
    let mut placements: Vec<CompiledPlacement> = Vec::new();
    let mut placement_parents_by_policy_id: HashMap<String, Vec<String>> = HashMap::new();
    let mut policy_id_by_name: HashMap<String, String> = HashMap::new();
    for (id, name) in &policy_name_by_id {
        policy_id_by_name.insert(name.clone(), id.clone());
    }

    for policy in &enabled_policies {
        let policy_name = policy_name_by_id
            .get(&policy.id)
            .cloned()
            .unwrap_or_else(|| policy.name.trim().to_string());
        let mut seen_parents_in_policy = HashSet::new();

        for placement in &policy.placements {
            let parent_name = match &placement.parent {
                GroupTargetRef::Policy { id } => {
                    if id == &policy.id {
                        diags.push(diagnostics::error(
                            diagnostics::PLACEMENT_PARENT_SELF,
                            diagnostics::policy_owner(&policy.id),
                            Some("placements"),
                            BTreeMap::new(),
                        ));
                        continue;
                    }
                    if disabled_policy_ids.contains(id) {
                        let disabled_name = policy_by_id
                            .get(id)
                            .map(|p| p.name.trim().to_string())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| id.clone());
                        diags.push(diagnostics::warning(
                            diagnostics::POLICY_DISABLED_REFERENCED,
                            diagnostics::policy_owner(&policy.id),
                            Some("placements"),
                            diagnostics::params(&[("name", disabled_name)]),
                        ));
                        policies_with_disabled_ref.insert(policy.id.clone());
                        continue;
                    }
                    let Some(parent_policy_name) = policy_name_by_id.get(id).cloned() else {
                        diags.push(diagnostics::error(
                            diagnostics::PLACEMENT_PARENT_MISSING,
                            diagnostics::policy_owner(&policy.id),
                            Some("placements"),
                            diagnostics::params(&[("target", id.clone())]),
                        ));
                        continue;
                    };

                    // Deduplicate against parent's manual.nodes: placement position wins.
                    if let Some(children) = manual_policy_members.get(id) {
                        if children.contains(&policy.id) {
                            diags.push(diagnostics::warning(
                                diagnostics::PLACEMENT_DUPLICATE_MEMBER,
                                diagnostics::policy_owner(&policy.id),
                                Some("placements"),
                                diagnostics::params(&[("parent", parent_policy_name.clone())]),
                            ));
                            if let Some(&parent_idx) = group_index_by_policy_id.get(id) {
                                compiled_groups[parent_idx]
                                    .proxies
                                    .retain(|member| member != &policy_name);
                            }
                            if let Some(refs) = manual_referenced_by.get_mut(&policy.id) {
                                refs.retain(|referrer| referrer != id);
                            }
                        }
                    }
                    parent_policy_name
                }
                GroupTargetRef::MainGroup => {
                    if topology.main_group.trim().is_empty() {
                        diags.push(diagnostics::error(
                            diagnostics::PLACEMENT_PARENT_MISSING,
                            diagnostics::policy_owner(&policy.id),
                            Some("placements"),
                            diagnostics::params(&[("target", "mainGroup".to_string())]),
                        ));
                        continue;
                    }
                    topology.main_group.clone()
                }
                GroupTargetRef::ProfileDefault { profile_id } => {
                    match resolve_profile_default(topology, profile_id) {
                        Some(name) => name,
                        None => {
                            diags.push(diagnostics::error(
                                diagnostics::PLACEMENT_PARENT_MISSING,
                                diagnostics::policy_owner(&policy.id),
                                Some("placements"),
                                diagnostics::params(&[(
                                    "target",
                                    describe_group_target_ref(&placement.parent),
                                )]),
                            ));
                            continue;
                        }
                    }
                }
                GroupTargetRef::ProfileGroup { profile_id, group } => {
                    match resolve_profile_group(topology, profile_id, group) {
                        Some(name) => name,
                        None => {
                            diags.push(diagnostics::error(
                                diagnostics::PLACEMENT_PARENT_MISSING,
                                diagnostics::policy_owner(&policy.id),
                                Some("placements"),
                                diagnostics::params(&[(
                                    "target",
                                    describe_group_target_ref(&placement.parent),
                                )]),
                            ));
                            continue;
                        }
                    }
                }
            };

            if !group_names.contains(&parent_name) {
                diags.push(diagnostics::error(
                    diagnostics::PLACEMENT_PARENT_NOT_GROUP,
                    diagnostics::policy_owner(&policy.id),
                    Some("placements"),
                    diagnostics::params(&[("target", parent_name)]),
                ));
                continue;
            }
            if parent_name == policy_name {
                diags.push(diagnostics::error(
                    diagnostics::PLACEMENT_PARENT_SELF,
                    diagnostics::policy_owner(&policy.id),
                    Some("placements"),
                    BTreeMap::new(),
                ));
                continue;
            }
            if !seen_parents_in_policy.insert(parent_name.clone()) {
                continue;
            }

            placement_parents_by_policy_id
                .entry(policy.id.clone())
                .or_default()
                .push(parent_name.clone());
            placements.push(CompiledPlacement {
                policy_name: policy_name.clone(),
                parent_group_name: parent_name,
                position: placement.position.clone(),
            });
        }
    }

    // Step 6: Cycle detection (3-color DFS over combined directed graph)
    detect_policy_cycles(
        topology,
        &compiled_groups,
        &placements,
        &policy_id_by_name,
        &mut diags,
    );

    // Step 7: Compile rules — policy-owned non-MATCH rules first (grouped in enabled policy
    // priority order, top-most policy wins), then independent rules in global order; MATCH/FINAL
    // rules keep their original relative position.
    let mut independent_rule_indices: Vec<usize> = Vec::new();
    let mut rule_indices_by_policy_id: HashMap<String, Vec<usize>> = HashMap::new();
    let mut orphan_policy_rule_indices: Vec<usize> = Vec::new();
    let mut match_rule_positions: Vec<(usize, usize)> = Vec::new();
    let mut non_match_before = 0usize;

    for (idx, rule) in overrides.rules.iter().enumerate() {
        if !rule.enabled {
            continue;
        }
        if is_match_condition(rule.condition.trim()) {
            // `MATCH`/`FINAL` rules keep their position relative to the original rule list so
            // priority grouping can never move a trailing catch-all ahead of other rules. The
            // count of non-MATCH rules before each MATCH maps it into the grouped order.
            match_rule_positions.push((idx, non_match_before));
            continue;
        }
        non_match_before += 1;
        match &rule.target {
            TargetRef::Policy { id } => {
                if policy_name_by_id.contains_key(id) {
                    rule_indices_by_policy_id
                        .entry(id.clone())
                        .or_default()
                        .push(idx);
                } else {
                    orphan_policy_rule_indices.push(idx);
                }
            }
            _ => independent_rule_indices.push(idx),
        }
    }

    let mut ordered_enabled_rule_indices: Vec<usize> = Vec::with_capacity(overrides.rules.len());
    for policy in &enabled_policies {
        if let Some(indices) = rule_indices_by_policy_id.remove(&policy.id) {
            ordered_enabled_rule_indices.extend(indices);
        }
    }
    ordered_enabled_rule_indices.extend(independent_rule_indices);
    ordered_enabled_rule_indices.extend(orphan_policy_rule_indices);
    for (match_ordinal, (idx, non_match_before)) in match_rule_positions.into_iter().enumerate() {
        let insert_at = (non_match_before + match_ordinal).min(ordered_enabled_rule_indices.len());
        ordered_enabled_rule_indices.insert(insert_at, idx);
    }

    let last_enabled_idx = ordered_enabled_rule_indices.last().copied();

    let mut compiled_rules: Vec<CompiledRule> = Vec::new();
    let mut rule_count_by_policy_id: HashMap<String, usize> = HashMap::new();
    let mut shadowed_custom_rule_count_by_policy_id: HashMap<String, usize> = HashMap::new();
    let mut seen_custom_rule_owner: HashMap<String, (String, String)> = HashMap::new();

    for idx in ordered_enabled_rule_indices {
        let rule = &overrides.rules[idx];
        let condition = rule.condition.trim();
        if condition.is_empty()
            || condition.starts_with('#')
            || condition.chars().any(|c| c == '\r' || c == '\n')
            || rule
                .modifiers
                .iter()
                .any(|m| m.chars().any(|c| c == '\r' || c == '\n'))
            || is_sub_rule_condition(condition)
        {
            diags.push(diagnostics::error(
                diagnostics::RULE_CONDITION_INVALID,
                diagnostics::rule_owner(&rule.id),
                Some("condition"),
                diagnostics::params(&[("condition", condition.to_string())]),
            ));
            continue;
        }

        let is_match = is_match_condition(condition);
        if is_match && Some(idx) != last_enabled_idx {
            diags.push(diagnostics::warning(
                diagnostics::RULE_MATCH_NOT_LAST,
                diagnostics::rule_owner(&rule.id),
                Some("condition"),
                BTreeMap::new(),
            ));
        }

        let mut owner_policy: Option<(String, String)> = None;
        let resolved_target = match &rule.target {
            TargetRef::Policy { id } => {
                if disabled_policy_ids.contains(id) {
                    let disabled_name = policy_by_id
                        .get(id)
                        .map(|p| p.name.trim().to_string())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| id.clone());
                    diags.push(diagnostics::warning(
                        diagnostics::POLICY_DISABLED_REFERENCED,
                        diagnostics::rule_owner(&rule.id),
                        Some("target"),
                        diagnostics::params(&[("name", disabled_name)]),
                    ));
                    if is_match {
                        // Never drop a fallback MATCH rule; redirect to mainGroup when non-empty.
                        let fallback = topology.main_group.trim();
                        if fallback.is_empty() {
                            Some("DIRECT".to_string())
                        } else {
                            Some(fallback.to_string())
                        }
                    } else {
                        None
                    }
                } else if let Some(name) = policy_name_by_id.get(id) {
                    *rule_count_by_policy_id.entry(id.clone()).or_insert(0) += 1;
                    owner_policy = Some((id.clone(), name.clone()));
                    Some(name.clone())
                } else {
                    diags.push(diagnostics::error(
                        diagnostics::RULE_TARGET_MISSING,
                        diagnostics::rule_owner(&rule.id),
                        Some("target"),
                        diagnostics::params(&[("target", id.clone())]),
                    ));
                    None
                }
            }
            TargetRef::MainGroup => {
                if topology.main_group.trim().is_empty() {
                    diags.push(diagnostics::error(
                        diagnostics::RULE_TARGET_MISSING,
                        diagnostics::rule_owner(&rule.id),
                        Some("target"),
                        diagnostics::params(&[("target", "mainGroup".to_string())]),
                    ));
                    None
                } else {
                    Some(topology.main_group.clone())
                }
            }
            TargetRef::ProfileDefault { profile_id } => {
                match resolve_profile_default(topology, profile_id) {
                    Some(name) => Some(name),
                    None => {
                        diags.push(diagnostics::error(
                            diagnostics::RULE_TARGET_MISSING,
                            diagnostics::rule_owner(&rule.id),
                            Some("target"),
                            diagnostics::params(&[("target", describe_target_ref(&rule.target))]),
                        ));
                        None
                    }
                }
            }
            TargetRef::ProfileGroup { profile_id, group } => {
                match resolve_profile_group(topology, profile_id, group) {
                    Some(name) => Some(name),
                    None => {
                        diags.push(diagnostics::error(
                            diagnostics::RULE_TARGET_MISSING,
                            diagnostics::rule_owner(&rule.id),
                            Some("target"),
                            diagnostics::params(&[("target", describe_target_ref(&rule.target))]),
                        ));
                        None
                    }
                }
            }
            TargetRef::Builtin { name } => match normalize_builtin_target(name) {
                Some(canonical) => Some(canonical),
                None => {
                    diags.push(diagnostics::error(
                        diagnostics::RULE_TARGET_MISSING,
                        diagnostics::rule_owner(&rule.id),
                        Some("target"),
                        diagnostics::params(&[("target", name.clone())]),
                    ));
                    None
                }
            },
        };

        if let Some(target) = resolved_target {
            let cond_key = normalize_rule_binding_key(condition, &rule.modifiers);
            if let Some((owner_id, owner_name)) = owner_policy {
                if let Some((winner_id, winner_name)) = seen_custom_rule_owner.get(&cond_key) {
                    if winner_id != &owner_id {
                        shadowed_by_policy_id
                            .entry(owner_id.clone())
                            .or_default()
                            .push(ShadowedBinding {
                                kind: "customRule".to_string(),
                                label: condition.to_string(),
                                shadowed_by_policy_id: winner_id.clone(),
                                shadowed_by_policy_name: winner_name.clone(),
                            });
                        *shadowed_custom_rule_count_by_policy_id
                            .entry(owner_id)
                            .or_insert(0) += 1;
                    }
                } else {
                    seen_custom_rule_owner.insert(cond_key, (owner_id, owner_name));
                }
            } else {
                seen_custom_rule_owner
                    .entry(cond_key)
                    .or_insert_with(|| (String::new(), target.clone()));
            }
            compiled_rules.push(CompiledRule {
                id: rule.id.clone(),
                line: render_rule_line(condition, &target, &rule.modifiers),
            });
        }
    }

    // Step 7b: Cross-layer shadowing — custom rules always precede rewritten profile rules,
    // so a custom rule with the same condition shadows any policy's `matched_rules` (or a
    // `merged_groups` target when every rule under that group is shadowed by custom rules).
    let mut shadowed_merged_group_count_by_policy_id: HashMap<String, usize> = HashMap::new();
    for (policy_id, bindings) in active_matched_bindings_by_policy_id {
        for (key, condition, in_active_topology) in bindings {
            if let Some((winner_id, winner_name)) = seen_custom_rule_owner.get(&key) {
                if winner_id != &policy_id {
                    shadowed_by_policy_id
                        .entry(policy_id.clone())
                        .or_default()
                        .push(ShadowedBinding {
                            kind: "matchedRule".to_string(),
                            label: condition,
                            shadowed_by_policy_id: winner_id.clone(),
                            shadowed_by_policy_name: winner_name.clone(),
                        });
                    if in_active_topology {
                        if let Some(count) = matched_rule_count_by_policy_id.get_mut(&policy_id) {
                            *count = count.saturating_sub(1);
                        }
                    }
                }
            }
        }
    }
    for (policy_id, targets) in &merged_targets_by_policy_id {
        for target in targets {
            let Some(entries) = topology.profile_rules_by_target.get(target) else {
                continue;
            };
            if entries.is_empty() {
                continue;
            }
            let mut first_external_winner: Option<(String, String)> = None;
            let all_shadowed_by_custom = entries.iter().all(|entry| {
                let key = normalize_rule_binding_key(&entry.condition, &entry.modifiers);
                match seen_custom_rule_owner.get(&key) {
                    Some((winner_id, winner_name)) if winner_id != policy_id => {
                        if first_external_winner.is_none() {
                            first_external_winner = Some((winner_id.clone(), winner_name.clone()));
                        }
                        true
                    }
                    _ => false,
                }
            });
            if all_shadowed_by_custom {
                if let Some((winner_id, winner_name)) = first_external_winner {
                    shadowed_by_policy_id
                        .entry(policy_id.clone())
                        .or_default()
                        .push(ShadowedBinding {
                            kind: "mergedGroup".to_string(),
                            label: target.clone(),
                            shadowed_by_policy_id: winner_id,
                            shadowed_by_policy_name: winner_name,
                        });
                    *shadowed_merged_group_count_by_policy_id
                        .entry(policy_id.clone())
                        .or_insert(0) += 1;
                }
            }
        }
    }

    // Step 8: Compute incoming edges, shadowing state & unused warnings
    let mut summaries = Vec::with_capacity(overrides.policies.len());
    for policy in &overrides.policies {
        let matched = matched_nodes_by_policy_id
            .get(&policy.id)
            .cloned()
            .unwrap_or_default();
        let rule_count = rule_count_by_policy_id
            .get(&policy.id)
            .copied()
            .unwrap_or(0);
        let shadowed_custom_count = shadowed_custom_rule_count_by_policy_id
            .get(&policy.id)
            .copied()
            .unwrap_or(0);
        let matched_rule_count = matched_rule_count_by_policy_id
            .get(&policy.id)
            .copied()
            .unwrap_or(0);
        let merged_group_targets = merged_targets_by_policy_id
            .get(&policy.id)
            .cloned()
            .unwrap_or_default();
        let inherited_rule_count: usize = merged_group_targets
            .iter()
            .filter_map(|t| topology.profile_rules_by_target.get(t))
            .map(Vec::len)
            .sum();
        let placement_parents = placement_parents_by_policy_id
            .get(&policy.id)
            .cloned()
            .unwrap_or_default();
        let mut referenced_by = manual_referenced_by
            .get(&policy.id)
            .cloned()
            .unwrap_or_default();
        referenced_by.sort();
        referenced_by.dedup();
        let shadowed_bindings = shadowed_by_policy_id.remove(&policy.id).unwrap_or_default();

        let shadowed_merged_count = shadowed_merged_group_count_by_policy_id
            .get(&policy.id)
            .copied()
            .unwrap_or(0);
        let effective_custom_rules = rule_count.saturating_sub(shadowed_custom_count);
        let effective_merged_groups = merged_group_targets
            .len()
            .saturating_sub(shadowed_merged_count);
        let effective_entries =
            effective_custom_rules + matched_rule_count + effective_merged_groups;
        let configured_entries =
            rule_count + policy.matched_rules.len() + policy.merged_groups.len();
        let has_placement_or_ref = !placement_parents.is_empty() || !referenced_by.is_empty();
        let is_valid_enabled = policy.enabled && policy_name_by_id.contains_key(&policy.id);

        let fully_shadowed = is_valid_enabled
            && configured_entries > 0
            && effective_entries == 0
            && !shadowed_bindings.is_empty()
            && !has_placement_or_ref;
        let unused = is_valid_enabled && configured_entries == 0 && !has_placement_or_ref;

        if unused && !policies_with_disabled_ref.contains(&policy.id) {
            diags.push(diagnostics::warning(
                diagnostics::POLICY_UNUSED,
                diagnostics::policy_owner(&policy.id),
                None,
                BTreeMap::new(),
            ));
        }

        summaries.push(CompiledPolicySummary {
            id: policy.id.clone(),
            name: policy.name.trim().to_string(),
            enabled: policy.enabled,
            matched_static_count: matched.len(),
            matched_static_nodes: matched,
            rule_count,
            matched_rule_count,
            inherited_rule_count,
            merged_group_targets,
            placement_parents,
            referenced_by_policies: referenced_by,
            shadowed_bindings,
            fully_shadowed,
            unused,
        });
    }

    CompiledPolicyPlan {
        groups: compiled_groups,
        placements,
        target_rewrites,
        rule_rewrites,
        compiled_rules,
        policies: summaries,
        diagnostics: diags,
        group_names,
        valid_targets,
    }
}

fn detect_policy_cycles(
    topology: &ComposedTopology,
    compiled_groups: &[CompiledPolicyGroup],
    placements: &[CompiledPlacement],
    policy_id_by_name: &HashMap<String, String>,
    diags: &mut Vec<Diagnostic>,
) {
    if policy_id_by_name.is_empty()
        && topology.dialer_proxy_edges.is_empty()
        && topology.proxy_dialer_proxies.is_empty()
        && topology.provider_dialer_proxies.is_empty()
    {
        return;
    }

    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (group_name, members) in &topology.group_members {
        let entry = adj.entry(group_name.clone()).or_default();
        for member in members {
            entry.push(member.clone());
        }
    }
    for (group_name, dialer_targets) in &topology.dialer_proxy_edges {
        let entry = adj.entry(group_name.clone()).or_default();
        for target in dialer_targets {
            entry.push(target.clone());
        }
    }
    // Node/provider dialer-proxy links are edges in their own right. They are
    // not only reachable through a group: two proxies can dial each other
    // without any policy/group, so every map entry must seed its own node.
    for (node, dialer) in &topology.proxy_dialer_proxies {
        adj.entry(node.clone()).or_default().push(dialer.clone());
    }
    for (provider, dialer) in &topology.provider_dialer_proxies {
        adj.entry(provider.clone())
            .or_default()
            .push(dialer.clone());
    }
    for group in compiled_groups {
        let entry = adj.entry(group.name.clone()).or_default();
        for member in &group.proxies {
            entry.push(member.clone());
            if let Some(dialer) = topology.proxy_dialer_proxies.get(member) {
                entry.push(dialer.clone());
            }
        }
        for provider in &group.use_providers {
            if let Some(dialer) = topology.provider_dialer_proxies.get(provider) {
                entry.push(dialer.clone());
            }
        }
    }
    for placement in placements {
        adj.entry(placement.parent_group_name.clone())
            .or_default()
            .push(placement.policy_name.clone());
    }

    struct CycleDfs<'a> {
        adj: &'a BTreeMap<String, Vec<String>>,
        compiled_groups: &'a [CompiledPolicyGroup],
        policy_id_by_name: &'a HashMap<String, String>,
        topology: &'a ComposedTopology,
        // 0 = unvisited, 1 = visiting, 2 = done
        color: HashMap<String, u8>,
        stack: Vec<String>,
        reported: HashSet<String>,
        diags: &'a mut Vec<Diagnostic>,
    }

    impl CycleDfs<'_> {
        fn has_dialer_edge(&self, from: &str, to: &str) -> bool {
            self.topology
                .dialer_proxy_edges
                .get(from)
                .is_some_and(|targets| targets.iter().any(|target| target == to))
                || self
                    .topology
                    .proxy_dialer_proxies
                    .get(from)
                    .is_some_and(|target| target == to)
                || self
                    .topology
                    .provider_dialer_proxies
                    .get(from)
                    .is_some_and(|target| target == to)
        }

        fn has_any_dialer_edge(&self, node: &str) -> bool {
            self.topology
                .dialer_proxy_edges
                .get(node)
                .is_some_and(|targets| !targets.is_empty())
                || self.topology.proxy_dialer_proxies.contains_key(node)
                || self.topology.provider_dialer_proxies.contains_key(node)
        }

        fn visit(&mut self, node: &str) {
            self.color.insert(node.to_string(), 1);
            self.stack.push(node.to_string());

            if let Some(neighbors) = self.adj.get(node) {
                for next in neighbors {
                    if !self.adj.contains_key(next) {
                        continue;
                    }
                    match self.color.get(next).copied().unwrap_or(0) {
                        0 => self.visit(next),
                        1 => {
                            if let Some(pos) = self.stack.iter().position(|n| n == next) {
                                let cycle_nodes = &self.stack[pos..];
                                let is_egress_edge = self.compiled_groups.iter().any(|group| {
                                    group.name == *node
                                        && group.proxies.iter().any(|member| member == next)
                                });
                                let is_dialer_edge = self.has_dialer_edge(node, next);
                                // Prefer the policy declaring the closing edge: `node` for
                                // `egress.nodes`, or the child (`next`) for `placements`.
                                let preferred_candidates = if is_egress_edge {
                                    [node, next.as_str()]
                                } else {
                                    [next.as_str(), node]
                                };
                                let owner_name = preferred_candidates
                                    .into_iter()
                                    .find(|candidate| {
                                        self.policy_id_by_name.contains_key(*candidate)
                                    })
                                    .or_else(|| {
                                        cycle_nodes.iter().map(String::as_str).find(|candidate| {
                                            self.policy_id_by_name.contains_key(*candidate)
                                        })
                                    });
                                let mut path: Vec<String> = cycle_nodes.to_vec();
                                path.push(next.clone());
                                if let Some(owner_name) = owner_name {
                                    // Ignore direct self-loop if already reported by step 4/5.
                                    if cycle_nodes.len() == 1 && cycle_nodes[0] == *next {
                                        continue;
                                    }
                                    let owner_id = &self.policy_id_by_name[owner_name];
                                    let key = format!("{owner_id}:{}", path.join("->"));
                                    if self.reported.insert(key) {
                                        let field = if is_egress_edge {
                                            "egress.nodes"
                                        } else {
                                            "placements"
                                        };
                                        self.diags.push(diagnostics::error(
                                            diagnostics::POLICY_CYCLE,
                                            diagnostics::policy_owner(owner_id),
                                            Some(field),
                                            diagnostics::params(&[("cycle", path.join(" -> "))]),
                                        ));
                                    }
                                } else if is_dialer_edge
                                    || cycle_nodes.iter().any(|n| self.has_any_dialer_edge(n))
                                {
                                    let key = format!("source:{}", path.join("->"));
                                    if self.reported.insert(key) {
                                        let owner_profile = self
                                            .topology
                                            .synthetic_groups
                                            .iter()
                                            .find(|g| cycle_nodes.contains(&g.name))
                                            .and_then(|g| g.profile_id.as_deref())
                                            .unwrap_or("composition");
                                        self.diags.push(diagnostics::error(
                                            diagnostics::SOURCE_DIALER_PROXY_CYCLE,
                                            diagnostics::source_owner(owner_profile),
                                            Some("dialerProxy"),
                                            diagnostics::params(&[("cycle", path.join(" -> "))]),
                                        ));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            self.stack.pop();
            self.color.insert(node.to_string(), 2);
        }
    }

    let nodes: Vec<String> = adj.keys().cloned().collect();
    let mut dfs = CycleDfs {
        adj: &adj,
        compiled_groups,
        policy_id_by_name,
        topology,
        color: HashMap::new(),
        stack: Vec::new(),
        reported: HashSet::new(),
        diags,
    };
    for node in nodes {
        if dfs.color.get(&node).copied().unwrap_or(0) == 0 {
            dfs.visit(&node);
        }
    }
}

/// Compile and return a localized error string when any `Error` diagnostic is present.
pub fn compile_validated_with_info_node_filter(
    topology: Option<&ComposedTopology>,
    overrides: &OverrideFileV2,
    exclude_info_nodes: bool,
) -> Result<CompiledPolicyPlan, String> {
    let plan = compile_with_info_node_filter(topology, overrides, exclude_info_nodes);
    if plan.has_errors() {
        Err(diagnostics::format_error_summary(&plan.diagnostics))
    } else {
        Ok(plan)
    }
}

/// Rewrite profile rule targets using pre-resolved `rule_rewrites` and `target_rewrites`.
/// Priority order (including single-rule vs. merged-group conflicts) is already resolved in `compile_with_info_node_filter()`.
pub fn rewrite_profile_rules(
    lines: &[String],
    target_rewrites: &HashMap<String, String>,
    rule_rewrites: &HashMap<String, String>,
) -> Vec<(String, Option<String>)> {
    lines
        .iter()
        .map(|line| rewrite_profile_rule_line(line, target_rewrites, rule_rewrites))
        .collect()
}

pub(crate) fn rewrite_profile_rule_line(
    line: &str,
    target_rewrites: &HashMap<String, String>,
    rule_rewrites: &HashMap<String, String>,
) -> (String, Option<String>) {
    if target_rewrites.is_empty() && rule_rewrites.is_empty() {
        return (line.to_string(), None);
    }
    let mut fields = split_top_level_fields(line);
    if fields.len() < 2 {
        return (line.to_string(), None);
    }
    let rule_type = fields[0].trim().to_ascii_uppercase();
    let (condition, target_index, modifiers_start) = if rule_type == "MATCH" || rule_type == "FINAL"
    {
        (fields[0].trim().to_string(), 1usize, 2usize)
    } else if fields.len() < 3 {
        return (line.to_string(), None);
    } else {
        (
            format!("{},{}", fields[0].trim(), fields[1].trim()),
            2usize,
            3usize,
        )
    };
    let original = fields[target_index].trim().to_string();

    if !rule_rewrites.is_empty() {
        let modifiers: Vec<String> = fields[modifiers_start..]
            .iter()
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .collect();
        let key = normalize_rule_binding_key(&condition, &modifiers);
        if let Some(replacement) = rule_rewrites.get(&key) {
            fields[target_index] = replacement.clone();
            return (fields.join(","), Some(original));
        }
    }

    if is_builtin_target(&original) {
        return (line.to_string(), None);
    }
    let Some(replacement) = target_rewrites.get(&original) else {
        return (line.to_string(), None);
    };
    fields[target_index] = replacement.clone();
    (fields.join(","), Some(original))
}

pub fn source_symbols_list(topology: &ComposedTopology) -> Vec<&SourceSymbols> {
    let mut sources: Vec<&SourceSymbols> = topology.sources.values().collect();
    sources.sort_by(|a, b| a.profile_id.cmp(&b.profile_id));
    sources
}

/// Build the serializable `PolicyTopology` snapshot containing synthesizer facts only
/// (user policies are excluded from `group_names` and `valid_targets`).
pub fn build_topology_snapshot(topology: &ComposedTopology) -> PolicyTopology {
    let sources = source_symbols_list(topology)
        .into_iter()
        .map(|source| {
            let mut groups: Vec<InspectedGroup> = source
                .group_map
                .iter()
                .map(|(original, resolved)| InspectedGroup {
                    original: original.clone(),
                    resolved: resolved.clone(),
                })
                .collect();
            groups.sort_by(|a, b| a.original.cmp(&b.original));
            InspectedSource {
                profile_id: source.profile_id.clone(),
                label: source.label.clone(),
                mode: source.mode,
                exit_group: source.exit_group.clone(),
                groups,
                proxies: source.proxies.clone(),
            }
        })
        .collect();
    let mut group_names: Vec<String> = topology.group_names.iter().cloned().collect();
    group_names.sort();
    let mut valid_targets: Vec<String> = topology.valid_targets.iter().cloned().collect();
    valid_targets.sort();

    PolicyTopology {
        main_group: topology.main_group.clone(),
        sources,
        synthetic_groups: topology.synthetic_groups.clone(),
        group_names,
        valid_targets,
        static_nodes: topology.static_nodes.clone(),
        has_proxy_providers: topology.has_proxy_providers,
        proxy_provider_keys: topology.proxy_provider_keys.clone(),
        group_members: topology.group_members.clone(),
        profile_rules_by_target: topology.profile_rules_by_target.clone(),
    }
}

/// Build the localized `PolicyWorkspace` for the Policies and Rules pages.
pub fn build_workspace(
    topology: &ComposedTopology,
    overrides: &OverrideFileV2,
    migration_report: Option<&[Diagnostic]>,
    exclude_info_nodes: bool,
) -> PolicyWorkspace {
    let plan = compile_with_info_node_filter(Some(topology), overrides, exclude_info_nodes);
    let claimed_groups: BTreeMap<String, String> = plan.target_rewrites.into_iter().collect();
    PolicyWorkspace {
        topology: build_topology_snapshot(topology),
        diagnostics: diagnostics::localize_diagnostics(&plan.diagnostics),
        summaries: plan.policies,
        claimed_groups,
        migration_report: migration_report
            .filter(|entries| !entries.is_empty())
            .map(diagnostics::localize_diagnostics),
        rule_workspace: Default::default(),
    }
}

/// Human-readable labels of enabled override owners that still reference a profile id.
/// Disabled policies never block profile deletion.
pub fn profile_reference_labels(overrides: &OverrideFileV2, profile_id: &str) -> Vec<String> {
    fn target_refs(target: &TargetRef, profile_id: &str) -> bool {
        matches!(
            target,
            TargetRef::ProfileDefault { profile_id: id }
                | TargetRef::ProfileGroup { profile_id: id, .. }
                if id == profile_id
        )
    }
    fn group_target_refs(target: &GroupTargetRef, profile_id: &str) -> bool {
        matches!(
            target,
            GroupTargetRef::ProfileDefault { profile_id: id }
                | GroupTargetRef::ProfileGroup { profile_id: id, .. }
                if id == profile_id
        )
    }
    fn profile_group_refs(group_ref: &ProfileGroupRef, profile_id: &str) -> bool {
        matches!(
            group_ref,
            ProfileGroupRef::ProfileDefault { profile_id: id }
                | ProfileGroupRef::ProfileGroup { profile_id: id, .. }
                if id == profile_id
        )
    }

    let mut labels = Vec::new();
    for rule in &overrides.rules {
        if rule.enabled && target_refs(&rule.target, profile_id) {
            labels.push(rule.condition.trim().to_string());
        }
    }
    for policy in &overrides.policies {
        if !policy.enabled {
            continue;
        }
        let merged_hit = policy
            .merged_groups
            .iter()
            .any(|group_ref| profile_group_refs(group_ref, profile_id));
        let placement_hit = policy
            .placements
            .iter()
            .any(|pl| group_target_refs(&pl.parent, profile_id));
        if merged_hit || placement_hit {
            labels.push(policy.name.trim().to_string());
        }
    }
    labels
}
