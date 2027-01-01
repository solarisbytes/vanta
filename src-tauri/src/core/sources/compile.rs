use super::diagnostics::{
    error, owner_set, owner_source, warning, SourceIssue, REMOTE_DANGLING_TARGET,
    REMOTE_PROVIDER_NAME_COLLISION, REMOTE_SHADOWED, REMOTE_UNBOUND_SLOT,
};
use super::store::validate_set_snapshot;
use super::{
    provider_name, snapshot_rel_path, RemoteSource, RuleBehavior, RuleFormat, SourcesFile,
};
use crate::core::composer::ComposedTopology;
use crate::core::models::{
    Diagnostic, OverrideFileV2, Policy, Rule, RuleSource, TargetRef, OVERRIDES_VERSION_V2,
};
use crate::core::paths::AppPaths;
use crate::core::policy;
use serde_yaml_ng::{Mapping, Value};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct RemoteCompileOutput {
    pub providers: Vec<(String, Value)>,
    pub rules: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

impl RemoteCompileOutput {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == crate::core::models::DiagnosticSeverity::Error)
    }
}

fn provider_value(set: &super::RemoteSet, path: &str) -> Value {
    let mut map = Mapping::new();
    map.insert(Value::from("type"), Value::from("file"));
    map.insert(Value::from("behavior"), Value::from(set.behavior.as_str()));
    map.insert(Value::from("format"), Value::from(set.format.as_str()));
    map.insert(Value::from("path"), Value::from(path));
    Value::Mapping(map)
}

#[allow(clippy::result_large_err)]
fn resolve_targets(
    topology: Option<&ComposedTopology>,
    policies: &[Policy],
    source: &RemoteSource,
    sets: &[(usize, &super::RemoteSet)],
    exclude_info_nodes: bool,
) -> Result<Vec<String>, Diagnostic> {
    let mut rules = Vec::with_capacity(sets.len());
    for (index, (_, set)) in sets.iter().enumerate() {
        let target = source.bindings.get(&set.intent).cloned().ok_or_else(|| {
            error(
                &SourceIssue::new(REMOTE_UNBOUND_SLOT, &[("slots", set.intent.clone())]),
                owner_set(&source.id, &set.id),
            )
        })?;
        rules.push(Rule {
            id: format!("rule-remote{index:08}"),
            condition: "DOMAIN,example.invalid".to_string(),
            target,
            modifiers: Vec::new(),
            enabled: true,
            note: None,
        });
    }
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: policies.to_vec(),
        rules,
    };
    let plan = policy::compile_with_info_node_filter(topology, &overrides, exclude_info_nodes);
    if plan.has_errors() {
        let target = source
            .bindings
            .values()
            .next()
            .map(describe_target)
            .unwrap_or_else(|| "unknown".to_string());
        return Err(error(
            &SourceIssue::new(REMOTE_DANGLING_TARGET, &[("target", target)]),
            owner_source(&source.id),
        ));
    }
    let mut resolved = Vec::with_capacity(sets.len());
    for (index, (_, _)) in sets.iter().enumerate() {
        let id = format!("rule-remote{index:08}");
        let line = plan
            .compiled_rules
            .iter()
            .find(|rule| rule.id == id)
            .map(|rule| rule.line.clone())
            .ok_or_else(|| {
                error(
                    &SourceIssue::new(REMOTE_DANGLING_TARGET, &[("target", "unknown".to_string())]),
                    owner_source(&source.id),
                )
            })?;
        let mut parts = line.splitn(3, ',');
        let _ty = parts.next();
        let _payload = parts.next();
        let target = parts.next().unwrap_or("").trim().to_string();
        if target.is_empty() {
            return Err(error(
                &SourceIssue::new(REMOTE_DANGLING_TARGET, &[("target", "unknown".to_string())]),
                owner_source(&source.id),
            ));
        }
        resolved.push(target);
    }
    Ok(resolved)
}

fn describe_target(target: &TargetRef) -> String {
    match target {
        TargetRef::Policy { id } => id.clone(),
        TargetRef::MainGroup => "mainGroup".to_string(),
        TargetRef::ProfileDefault { profile_id } => format!("{profile_id} (default)"),
        TargetRef::ProfileGroup { profile_id, group } => format!("{profile_id}:{group}"),
        TargetRef::Builtin { name } => name.clone(),
    }
}

pub fn compile_remote_sources(
    paths: &AppPaths,
    sources: &SourcesFile,
    topology: Option<&ComposedTopology>,
    policies: &[Policy],
    local_rule_lines: &[String],
    existing_provider_names: &HashSet<String>,
    exclude_info_nodes: bool,
) -> RemoteCompileOutput {
    let mut output = RemoteCompileOutput::default();
    let mut ordered: Vec<(usize, &RemoteSource)> = sources
        .sources
        .iter()
        .enumerate()
        .filter(|(_, source)| source.enabled)
        .collect();
    ordered.sort_by_key(|(index, source)| (source.priority, *index));

    for (_, source) in ordered {
        if !super::is_valid_source_id(&source.id) {
            continue;
        }
        let enabled_sets: Vec<(usize, &super::RemoteSet)> = source
            .sets
            .iter()
            .enumerate()
            .filter(|(_, set)| set.enabled)
            .collect();
        if enabled_sets.is_empty() {
            continue;
        }
        let mut source_failed = false;
        for (_, set) in &enabled_sets {
            if let Err(diag) = validate_set_snapshot(paths, &source.id, set) {
                output.diagnostics.push(diag);
                source_failed = true;
            }
            let Some(snapshot) = set.snapshot.as_ref() else {
                continue;
            };
            let expected = snapshot_rel_path(&source.id, &set.id, &snapshot.sha256, set.format);
            if snapshot.path != expected
                || !crate::core::config_engine::is_safe_relative_provider_path(&snapshot.path)
            {
                output.diagnostics.push(error(
                    &SourceIssue::new(
                        super::diagnostics::REMOTE_SNAPSHOT_MISSING,
                        &[("setId", set.id.clone())],
                    ),
                    owner_set(&source.id, &set.id),
                ));
                source_failed = true;
            }
        }
        if source_failed {
            continue;
        }
        let resolved = match resolve_targets(
            topology,
            policies,
            source,
            &enabled_sets,
            exclude_info_nodes,
        ) {
            Ok(targets) => targets,
            Err(diag) => {
                output.diagnostics.push(diag);
                continue;
            }
        };
        let mut provider_entries = Vec::new();
        let mut rule_lines = Vec::new();
        let mut collision = false;
        for ((_, set), target) in enabled_sets.iter().zip(resolved.iter()) {
            let Some(snapshot) = set.snapshot.as_ref() else {
                continue;
            };
            let name = provider_name(&source.id, &set.id);
            if existing_provider_names.contains(&name) {
                output.diagnostics.push(error(
                    &SourceIssue::new(REMOTE_PROVIDER_NAME_COLLISION, &[("name", name.clone())]),
                    owner_source(&source.id),
                ));
                collision = true;
                break;
            }
            provider_entries.push((name.clone(), provider_value(set, &snapshot.path)));
            rule_lines.push(format!("RULE-SET,{name},{target}"));
            let exact = format!("RULE-SET,{name},");
            let mut shadowed = local_rule_lines
                .iter()
                .any(|line| line.trim_start().starts_with(&exact));
            if !shadowed && set.format != RuleFormat::Mrs {
                let abs = paths.root.join(&snapshot.path);
                if let Ok(bytes) = std::fs::read(&abs) {
                    if let Ok(Some(entries)) =
                        super::parse::expand_set_entries(set.format, set.behavior, &bytes)
                    {
                        shadowed = entries
                            .iter()
                            .take(20_000)
                            .any(|entry| entry_shadowed(entry, local_rule_lines));
                    }
                }
            }
            if shadowed {
                output.diagnostics.push(warning(
                    REMOTE_SHADOWED,
                    owner_set(&source.id, &set.id),
                    BTreeMap::from([("setId".to_string(), set.id.clone())]),
                ));
            }
        }
        if collision {
            continue;
        }
        output.providers.extend(provider_entries);
        output.rules.extend(rule_lines);
    }
    output
}

fn entry_shadowed(entry: &str, local_rule_lines: &[String]) -> bool {
    let lower = entry.to_ascii_lowercase();
    for line in local_rule_lines {
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        if parts.len() < 3 {
            continue;
        }
        let rule_type = parts[0].to_ascii_uppercase();
        let payload = parts[1].to_ascii_lowercase();
        if payload.is_empty() {
            continue;
        }
        match rule_type.as_str() {
            "DOMAIN-KEYWORD" if lower.contains(&payload) => return true,
            "DOMAIN-SUFFIX"
                if lower == payload
                    || lower.ends_with(&format!(".{payload}"))
                    || lower
                        .strip_prefix("+.")
                        .is_some_and(|d| d == payload || d.ends_with(&format!(".{payload}")))
                    || lower
                        .strip_prefix("*.")
                        .is_some_and(|d| d == payload || d.ends_with(&format!(".{payload}"))) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

#[allow(clippy::result_large_err)]
pub fn validate_bindings_for_slots(
    topology: Option<&ComposedTopology>,
    policies: &[Policy],
    bindings: &BTreeMap<String, TargetRef>,
    slot_ids: &[String],
    exclude_info_nodes: bool,
) -> Result<(), Diagnostic> {
    let mut rules = Vec::new();
    for (index, slot) in slot_ids.iter().enumerate() {
        let Some(target) = bindings.get(slot).cloned() else {
            return Err(error(
                &SourceIssue::new(REMOTE_UNBOUND_SLOT, &[("slots", slot.clone())]),
                owner_source("new"),
            ));
        };
        rules.push(Rule {
            id: format!("rule-slot{index:08}"),
            condition: "DOMAIN,example.invalid".to_string(),
            target,
            modifiers: Vec::new(),
            enabled: true,
            note: None,
        });
    }
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: policies.to_vec(),
        rules: rules.clone(),
    };
    let plan = policy::compile_with_info_node_filter(topology, &overrides, exclude_info_nodes);
    let missing_target = rules.iter().find(|rule| {
        !plan
            .compiled_rules
            .iter()
            .any(|compiled| compiled.id == rule.id)
    });
    if plan.has_errors() || missing_target.is_some() {
        let target = missing_target
            .map(|rule| describe_target(&rule.target))
            .unwrap_or_else(|| {
                bindings
                    .values()
                    .next()
                    .map(describe_target)
                    .unwrap_or_else(|| "unknown".to_string())
            });
        return Err(error(
            &SourceIssue::new(REMOTE_DANGLING_TARGET, &[("target", target)]),
            owner_source("new"),
        ));
    }
    Ok(())
}

/// Expand remote `RULE-SET` lines into concrete rules for the local rule tester.
/// `mrs` snapshots remain `RULE-SET` (approximate in the tester).
pub fn expand_rule_plan_remote_rules(
    paths: &AppPaths,
    sources: &SourcesFile,
    planned: &mut Vec<crate::core::models::PlannedRule>,
) {
    let mut expansions: Vec<(String, Vec<crate::core::models::PlannedRule>)> = Vec::new();
    for rule in planned.iter() {
        let line = rule.line.trim();
        let Some(rest) = line.strip_prefix("RULE-SET,") else {
            continue;
        };
        let mut parts = rest.splitn(2, ',');
        let Some(provider) = parts.next() else {
            continue;
        };
        let Some(target) = parts.next() else {
            continue;
        };
        let Some((source, set)) = find_set_by_provider(sources, provider) else {
            continue;
        };
        let Some(snapshot) = set.snapshot.as_ref() else {
            continue;
        };
        let abs = paths.root.join(&snapshot.path);
        let Ok(bytes) = std::fs::read(&abs) else {
            continue;
        };
        let Ok(Some(entries)) = super::parse::expand_set_entries(set.format, set.behavior, &bytes)
        else {
            continue;
        };
        let mut expanded = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let expanded_line = match set.behavior {
                RuleBehavior::Domain => {
                    if let Some(domain) = entry.strip_prefix("+.") {
                        format!("DOMAIN-SUFFIX,{domain},{target}")
                    } else if let Some(domain) = entry.strip_prefix("*.") {
                        format!("DOMAIN-SUFFIX,{domain},{target}")
                    } else {
                        format!("DOMAIN,{entry},{target}")
                    }
                }
                RuleBehavior::Ipcidr => {
                    let kind = if entry.contains(':') {
                        "IP-CIDR6"
                    } else {
                        "IP-CIDR"
                    };
                    format!("{kind},{entry},{target}")
                }
                RuleBehavior::Classical => {
                    let parts: Vec<&str> = entry.split(',').map(str::trim).collect();
                    if parts.len() < 2 {
                        continue;
                    }
                    let mut out = format!("{},{}", parts[0], parts[1]);
                    out.push(',');
                    out.push_str(target);
                    for modifier in parts.iter().skip(2) {
                        out.push(',');
                        out.push_str(modifier);
                    }
                    out
                }
            };
            expanded.push(crate::core::models::PlannedRule {
                id: format!("{}:remote:{index}", rule.id),
                line: expanded_line,
                source: RuleSource::Remote,
                source_profile_id: None,
                source_profile_name: Some(source.name.clone()),
                rewritten_from: None,
            });
        }
        expansions.push((rule.id.clone(), expanded));
    }
    if expansions.is_empty() {
        return;
    }
    let mut next = Vec::with_capacity(planned.len());
    for rule in planned.drain(..) {
        if let Some((_, expanded)) = expansions.iter().find(|(id, _)| id == &rule.id) {
            next.extend(expanded.iter().cloned());
        } else {
            next.push(rule);
        }
    }
    *planned = next;
}

fn find_set_by_provider<'a>(
    sources: &'a SourcesFile,
    provider: &str,
) -> Option<(&'a RemoteSource, &'a super::RemoteSet)> {
    for source in &sources.sources {
        for set in &source.sets {
            if provider_name(&source.id, &set.id) == provider {
                return Some((source, set));
            }
        }
    }
    None
}
