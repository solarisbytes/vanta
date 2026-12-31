use crate::core::config_engine::{is_safe_provider_name, DEFAULT_BASE_YAML};
use crate::core::models::{
    ComposeDiagnostics, ComposeRename, CompositionSourceMode, Diagnostic, GroupTargetRef,
    ProfileRuleEntry, SyntheticGroup,
};
use crate::core::policy::diagnostics;
use crate::core::policy::filter::InfoNodeFilter;
use crate::t;
use regex::Regex;
use serde_yaml_ng::{Mapping, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

const BUILTIN_TARGETS: &[&str] = &[
    "DIRECT",
    "REJECT",
    "REJECT-DROP",
    "PASS",
    "COMPATIBLE",
    "GLOBAL",
];

const INHERITED_TOP_LEVEL_KEYS: &[&str] = &["dns", "sniffer", "hosts", "profile"];
const DEFAULT_PROBE_URL: &str = crate::core::models::DEFAULT_DELAY_TEST_URL;
const DEFAULT_PROBE_INTERVAL: u64 = 600;
const DEFAULT_PROBE_TOLERANCE: u64 = 150;

pub struct SourceInput<'a> {
    pub profile_id: &'a str,
    pub label: &'a str,
    pub mode: CompositionSourceMode,
    pub raw_yaml: &'a str,
    pub dialer_proxy: Option<&'a GroupTargetRef>,
}

#[derive(Debug, Clone)]
pub struct ComposeOptions {
    pub include_auto_group: bool,
    pub primary_group_name: String,
    pub auto_group_name: String,
    pub probe_url: String,
    /// Enabled policy `id -> name` map so source-level `dialer-proxy` can target user policies.
    pub policy_names: BTreeMap<String, String>,
    /// Global subscription info-node filter. Defaults to disabled for pure composition callers.
    pub info_node_filter: InfoNodeFilter,
}

impl Default for ComposeOptions {
    fn default() -> Self {
        Self {
            include_auto_group: false,
            primary_group_name: "PROXY".to_string(),
            auto_group_name: "AUTO".to_string(),
            probe_url: DEFAULT_PROBE_URL.to_string(),
            policy_names: BTreeMap::new(),
            info_node_filter: InfoNodeFilter::default(),
        }
    }
}

impl ComposeOptions {
    pub fn with_policy_names_and_probe_url(
        policy_names: BTreeMap<String, String>,
        probe_url: String,
    ) -> Self {
        Self {
            policy_names,
            probe_url,
            ..Self::default()
        }
    }

    pub fn with_info_node_filter(mut self, info_node_filter: InfoNodeFilter) -> Self {
        self.info_node_filter = info_node_filter;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedRuleOrigin {
    pub line: String,
    pub source_profile_id: Option<String>,
    pub source_profile_name: Option<String>,
}

/// Compile-time symbol table for one composed source: original names mapped to final names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSymbols {
    pub profile_id: String,
    pub label: String,
    pub mode: CompositionSourceMode,
    pub exit_group: Option<String>,
    pub proxies: Vec<String>,
    pub proxy_map: HashMap<String, String>,
    pub group_map: HashMap<String, String>,
}

/// Read-only topology facts produced by the multi-profile composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedTopology {
    pub main_group: String,
    pub sources: HashMap<String, SourceSymbols>,
    pub group_names: HashSet<String>,
    pub valid_targets: HashSet<String>,
    /// Groups that exist only because the composer synthesized them.
    pub synthetic_groups: Vec<SyntheticGroup>,
    /// Final static node names across enabled sources, deduplicated in topology order.
    pub static_nodes: Vec<String>,
    /// True when the composed output defines at least one `proxy-providers` entry.
    pub has_proxy_providers: bool,
    /// Final `proxy-providers` keys used for `use` in `filter` egress policies.
    pub proxy_provider_keys: Vec<String>,
    /// Current `proxies` members per composed policy group.
    pub group_members: BTreeMap<String, Vec<String>>,
    /// Profile rules (including synthesized `MATCH`) grouped by resolved target name.
    pub profile_rules_by_target: BTreeMap<String, Vec<ProfileRuleEntry>>,
    /// Final static proxy name -> resolved `dialer-proxy` target.
    pub proxy_dialer_proxies: BTreeMap<String, String>,
    /// Final `proxy-providers` key -> resolved `override.dialer-proxy` target.
    pub provider_dialer_proxies: BTreeMap<String, String>,
    /// Composed group name -> `dialer-proxy` targets referenced by its members/providers/self.
    pub dialer_proxy_edges: BTreeMap<String, Vec<String>>,
    /// Non-blocking warnings produced while compiling source-level directives.
    pub source_diagnostics: Vec<Diagnostic>,
}

impl ComposedTopology {
    pub fn from_base_yaml() -> Self {
        let mut group_names = HashSet::new();
        group_names.insert("PROXY".to_string());
        let mut valid_targets = builtin_target_set();
        valid_targets.insert("PROXY".to_string());
        let mut group_members = BTreeMap::new();
        group_members.insert("PROXY".to_string(), vec!["DIRECT".to_string()]);
        let mut profile_rules_by_target = BTreeMap::new();
        profile_rules_by_target.insert(
            "DIRECT".to_string(),
            vec![ProfileRuleEntry {
                condition: "MATCH".to_string(),
                modifiers: Vec::new(),
            }],
        );
        Self {
            main_group: "PROXY".to_string(),
            sources: HashMap::new(),
            group_names,
            valid_targets,
            synthetic_groups: Vec::new(),
            static_nodes: Vec::new(),
            has_proxy_providers: false,
            proxy_provider_keys: Vec::new(),
            group_members,
            profile_rules_by_target,
            proxy_dialer_proxies: BTreeMap::new(),
            provider_dialer_proxies: BTreeMap::new(),
            dialer_proxy_edges: BTreeMap::new(),
            source_diagnostics: Vec::new(),
        }
    }
}

fn builtin_target_set() -> HashSet<String> {
    BUILTIN_TARGETS
        .iter()
        .map(|name| (*name).to_string())
        .collect()
}

#[derive(Debug, Clone)]
pub struct ComposeOutput {
    pub yaml: String,
    pub diagnostics: ComposeDiagnostics,
    pub rule_origins: Vec<ComposedRuleOrigin>,
    pub topology: ComposedTopology,
}

struct ParsedSource<'a> {
    input: &'a SourceInput<'a>,
    root_map: Mapping,
}

struct SourceBucket {
    profile_id: String,
    label: String,
    mode: CompositionSourceMode,
    proxies: Vec<Value>,
    proxy_names: Vec<String>,
    proxy_groups: Vec<Value>,
    proxy_providers: Vec<(String, Value)>,
    rule_providers: Vec<(String, Value)>,
    rules: Vec<String>,
    proxy_map: HashMap<String, String>,
    group_map: HashMap<String, String>,
    dedicated_group_name: Option<String>,
}

/// Pure multi-profile YAML compiler.
///
/// - 0 sources: returns `DEFAULT_BASE_YAML`.
/// - 1 `Full` source (Fast Path): returns `raw_yaml` verbatim with zero mutation.
/// - 1 `Full` + N `NodesOnly` (Primary-Preserving Path): keeps the primary `Full` source's
///   group names, broad proxy rules, `MATCH`, and top-level keys untouched, attaching each
///   `NodesOnly` dedicated selector group into the primary egress selector group.
/// - 0 `Full` (1+ `NodesOnly`) or >=2 `Full` sources (Synthetic Entry Path): reserves
///   language-neutral `PROXY` (and optional `AUTO`), disambiguates collisions deterministically,
///   remaps all references, isolates `include-all*` per source, and appends `MATCH,PROXY`.
pub fn compose_sources(
    sources: &[SourceInput<'_>],
    options: &ComposeOptions,
) -> Result<ComposeOutput, String> {
    if sources.is_empty() {
        return Ok(ComposeOutput {
            yaml: DEFAULT_BASE_YAML.to_string(),
            diagnostics: ComposeDiagnostics::default(),
            rule_origins: extract_rule_origins(DEFAULT_BASE_YAML, None, None),
            topology: ComposedTopology::from_base_yaml(),
        });
    }

    // Fast Path: single full source without source-level `dialer-proxy` -> verbatim pass-through.
    if sources.len() == 1
        && sources[0].mode == CompositionSourceMode::Full
        && sources[0].dialer_proxy.is_none()
    {
        let src = &sources[0];
        let mut root = parse_source_root(src)?;
        let filter_changed = apply_info_node_filter_to_root(&mut root, &options.info_node_filter);
        let filtered_yaml = if filter_changed {
            Some(
                serde_yaml_ng::to_string(&Value::Mapping(root.clone()))
                    .map_err(|e| t!("config.composer.synthesizeRuntimeFailed", e = e))?,
            )
        } else {
            None
        };
        let proxy_count = root
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
            .map_or(0, Vec::len);
        let group_count = root
            .get(Value::from("proxy-groups"))
            .and_then(Value::as_sequence)
            .map_or(0, Vec::len);
        let rules_seq = root
            .get(Value::from("rules"))
            .and_then(Value::as_sequence)
            .cloned()
            .unwrap_or_default();
        let rule_origins: Vec<ComposedRuleOrigin> = rules_seq
            .iter()
            .filter_map(Value::as_str)
            .map(|line| ComposedRuleOrigin {
                line: line.to_string(),
                source_profile_id: Some(src.profile_id.to_string()),
                source_profile_name: Some(src.label.to_string()),
            })
            .collect();
        let mut proxy_map = HashMap::new();
        let mut proxy_names = Vec::new();
        if let Some(proxies) = root
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
        {
            for proxy in proxies {
                if let Some(name) = proxy
                    .as_mapping()
                    .and_then(|m| m.get(Value::from("name")))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    proxy_map.insert(name.to_string(), name.to_string());
                    proxy_names.push(name.to_string());
                }
            }
        }
        let mut group_map = HashMap::new();
        if let Some(groups) = root
            .get(Value::from("proxy-groups"))
            .and_then(Value::as_sequence)
        {
            for group in groups {
                if let Some(name) = group
                    .as_mapping()
                    .and_then(|m| m.get(Value::from("name")))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    group_map.insert(name.to_string(), name.to_string());
                }
            }
        }
        let main_group = resolve_main_group(&root, &group_map);
        let group_names_vec: Vec<String> = group_map.keys().cloned().collect();
        let group_members = root
            .get(Value::from("proxy-groups"))
            .and_then(Value::as_sequence)
            .map(|groups| extract_group_members_map(groups))
            .unwrap_or_default();
        let proxy_provider_keys = extract_provider_keys(&root);
        let profile_rules_by_target = extract_profile_rules_by_target(&rule_origins);
        let mut sources_map = HashMap::new();
        sources_map.insert(
            src.profile_id.to_string(),
            SourceSymbols {
                profile_id: src.profile_id.to_string(),
                label: src.label.to_string(),
                mode: src.mode,
                exit_group: Some(main_group.clone()),
                proxies: proxy_names.clone(),
                proxy_map,
                group_map,
            },
        );
        let (proxy_dialer_proxies, provider_dialer_proxies, dialer_proxy_edges) = {
            let empty_map = Mapping::new();
            let pp_map = root
                .get(Value::from("proxy-providers"))
                .and_then(Value::as_mapping)
                .unwrap_or(&empty_map);
            let proxies_slice = root
                .get(Value::from("proxies"))
                .and_then(Value::as_sequence)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let groups_slice = root
                .get(Value::from("proxy-groups"))
                .and_then(Value::as_sequence)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            extract_dialer_proxy_topology(proxies_slice, pp_map, groups_slice)
        };
        let topology = build_topology(
            sources_map,
            main_group,
            proxy_names,
            group_names_vec,
            Vec::new(),
            proxy_provider_keys,
            group_members,
            profile_rules_by_target,
            proxy_dialer_proxies,
            provider_dialer_proxies,
            dialer_proxy_edges,
            Vec::new(),
        );
        return Ok(ComposeOutput {
            yaml: filtered_yaml.unwrap_or_else(|| src.raw_yaml.to_string()),
            diagnostics: ComposeDiagnostics {
                source_count: 1,
                proxy_count,
                group_count,
                rule_count: rule_origins.len(),
                renames: Vec::new(),
                multi_full_warning: false,
                synthetic_groups: Vec::new(),
                warnings: Vec::new(),
            },
            rule_origins,
            topology,
        });
    }

    // Step 0: parse all sources and reject unsupported features (`sub-rules` / `SUB-RULE`).
    let mut parsed_sources = Vec::with_capacity(sources.len());
    for src in sources {
        let mut root_map = parse_source_root(src)?;
        if src.mode == CompositionSourceMode::Full {
            reject_sub_rules(&root_map, src.label)?;
        }
        apply_info_node_filter_to_root(&mut root_map, &options.info_node_filter);
        parsed_sources.push(ParsedSource {
            input: src,
            root_map,
        });
    }

    let full_indices: Vec<usize> = parsed_sources
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| (s.input.mode == CompositionSourceMode::Full).then_some(idx))
        .collect();

    // Primary-Preserving mode when there is exactly one `Full` source that has an attachable
    // `select` egress group (the default "1 primary rules source + N node sources" workflow).
    let primary_host_idx = if full_indices.len() == 1 {
        let idx = full_indices[0];
        if !find_primary_attach_selectors(&parsed_sources[idx].root_map).is_empty() {
            Some(idx)
        } else {
            None
        }
    } else {
        None
    };

    let synthesize_top_entry = primary_host_idx.is_none();

    let mut used_proxy_names: HashSet<String> = BUILTIN_TARGETS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let mut used_proxy_providers: HashSet<String> = HashSet::new();
    let mut used_rule_providers: HashSet<String> = HashSet::new();
    let mut renames: Vec<ComposeRename> = Vec::new();

    // Reserve synthetic top-level group names BEFORE processing sources when synthesizing top entry.
    if synthesize_top_entry {
        used_proxy_names.insert(options.primary_group_name.clone());
        if options.include_auto_group {
            used_proxy_names.insert(options.auto_group_name.clone());
        }
    }

    // In Primary-Preserving mode, process the single `Full` source first so it keeps 100% of its
    // original proxy/group/provider names untouched, then process all `NodesOnly` sources in order.
    let processing_order: Vec<usize> = if let Some(host_idx) = primary_host_idx {
        let mut order = Vec::with_capacity(parsed_sources.len());
        order.push(host_idx);
        for idx in 0..parsed_sources.len() {
            if idx != host_idx {
                order.push(idx);
            }
        }
        order
    } else {
        (0..parsed_sources.len()).collect()
    };

    // Step 1 & Step 2: extract buckets, isolate provider paths, resolve collisions, remap references.
    let mut buckets_by_index: Vec<Option<SourceBucket>> =
        (0..parsed_sources.len()).map(|_| None).collect();
    for idx in processing_order {
        let parsed = &parsed_sources[idx];
        let bucket = build_source_bucket(
            parsed,
            &mut used_proxy_names,
            &mut used_proxy_providers,
            &mut used_rule_providers,
            &mut renames,
        )?;
        buckets_by_index[idx] = Some(bucket);
    }
    let mut buckets: Vec<SourceBucket> = buckets_by_index
        .into_iter()
        .map(|b| b.expect("bucket populated"))
        .collect();

    // Step 3: assemble groups & top-level routing topology.
    let mut all_proxies: Vec<Value> = Vec::new();
    let mut all_proxy_providers = Mapping::new();
    let mut all_rule_providers = Mapping::new();
    let mut all_groups: Vec<Value> = Vec::new();
    let mut final_rules: Vec<String> = Vec::new();
    let mut rule_origins: Vec<ComposedRuleOrigin> = Vec::new();

    // Build dedicated selector groups for every `NodesOnly` source (and any `Full` source that has
    // proxies/providers but zero policy groups).
    for bucket in &mut buckets {
        let needs_dedicated = bucket.mode == CompositionSourceMode::NodesOnly
            || (bucket.proxy_groups.is_empty()
                && (!bucket.proxy_names.is_empty() || !bucket.proxy_providers.is_empty()));
        if needs_dedicated {
            let group_name = allocate_unique_name(
                &bucket.label,
                &bucket.label,
                &mut used_proxy_names,
                false,
                None,
            );
            let group_val = build_source_selector_group(
                &group_name,
                &bucket.proxy_names,
                &bucket
                    .proxy_providers
                    .iter()
                    .map(|(k, _)| k.clone())
                    .collect::<Vec<_>>(),
            );
            bucket.dedicated_group_name = Some(group_name);
            bucket.proxy_groups.push(group_val);
        }
    }

    let primary_group_name = if options.primary_group_name.trim().is_empty() {
        "PROXY".to_string()
    } else {
        options.primary_group_name.clone()
    };
    let main_group = if let Some(host_idx) = primary_host_idx {
        resolve_main_group(
            &parsed_sources[host_idx].root_map,
            &buckets[host_idx].group_map,
        )
    } else {
        primary_group_name.clone()
    };
    let mut source_symbols = HashMap::new();
    for (idx, bucket) in buckets.iter().enumerate() {
        let exit_group = if let Some(dedicated) = &bucket.dedicated_group_name {
            Some(dedicated.clone())
        } else if Some(idx) == primary_host_idx {
            Some(main_group.clone())
        } else if bucket.mode == CompositionSourceMode::Full {
            Some(resolve_main_group(
                &parsed_sources[idx].root_map,
                &bucket.group_map,
            ))
        } else {
            None
        };
        source_symbols.insert(
            bucket.profile_id.clone(),
            SourceSymbols {
                profile_id: bucket.profile_id.clone(),
                label: bucket.label.clone(),
                mode: bucket.mode,
                exit_group,
                proxies: bucket.proxy_names.clone(),
                proxy_map: bucket.proxy_map.clone(),
                group_map: bucket.group_map.clone(),
            },
        );
    }

    // Step 2.5: inject source-level `dialer-proxy` after remapping and symbol resolution so
    // chained relays require zero cloned nodes and never mutate raw profile YAML files.
    let mut source_diagnostics: Vec<Diagnostic> = Vec::new();
    for (idx, bucket) in buckets.iter_mut().enumerate() {
        let Some(target_ref) = parsed_sources[idx].input.dialer_proxy else {
            continue;
        };
        let Some(resolved) = resolve_source_dialer_proxy(
            target_ref,
            &source_symbols,
            &main_group,
            &options.policy_names,
        ) else {
            return Err(t!(
                "config.composer.sourceDialerProxyMissing",
                source = bucket.label,
                target = describe_dialer_proxy_ref(target_ref)
            ));
        };
        let own_exit = source_symbols
            .get(&bucket.profile_id)
            .and_then(|s| s.exit_group.as_deref());
        let is_self_cycle = bucket.dedicated_group_name.as_deref() == Some(resolved.as_str())
            || own_exit == Some(resolved.as_str());
        if is_self_cycle {
            return Err(t!(
                "config.composer.sourceDialerProxyCycle",
                cycle = format!("{} -> {}", bucket.label, resolved)
            ));
        }
        let overwritten = inject_source_dialer_proxy(bucket, &resolved);
        if overwritten > 0 {
            source_diagnostics.push(diagnostics::warning(
                diagnostics::SOURCE_DIALER_PROXY_OVERWRITTEN,
                diagnostics::source_owner(&bucket.profile_id),
                Some("dialerProxy"),
                diagnostics::params(&[
                    ("source", bucket.label.clone()),
                    ("count", overwritten.to_string()),
                    ("target", resolved),
                ]),
            ));
        }
    }

    for bucket in &buckets {
        all_proxies.extend(bucket.proxies.iter().cloned());
        for (name, val) in &bucket.proxy_providers {
            all_proxy_providers.insert(Value::from(name.as_str()), val.clone());
        }
        for (name, val) in &bucket.rule_providers {
            all_rule_providers.insert(Value::from(name.as_str()), val.clone());
        }
    }

    if let Some(host_idx) = primary_host_idx {
        assemble_primary_preserving_topology(
            host_idx,
            &parsed_sources[host_idx].root_map,
            &buckets,
            &mut all_groups,
            &mut final_rules,
            &mut rule_origins,
        );
    } else {
        let has_any_nodes = !all_proxies.is_empty() || !all_proxy_providers.is_empty();
        assemble_synthetic_entry_topology(
            &buckets,
            options,
            has_any_nodes,
            &mut all_groups,
            &mut final_rules,
            &mut rule_origins,
        );
    }

    // Build final YAML mapping: inherit base top-level keys from highest-priority `Full` source.
    let mut output_root = Mapping::new();
    if let Some(&first_full_idx) = full_indices.first() {
        let base_map = &parsed_sources[first_full_idx].root_map;
        for key in INHERITED_TOP_LEVEL_KEYS {
            if let Some(value) = base_map.get(Value::from(*key)) {
                output_root.insert(Value::from(*key), value.clone());
            }
        }
    }

    output_root.insert(Value::from("proxies"), Value::Sequence(all_proxies.clone()));
    let (proxy_dialer_proxies, provider_dialer_proxies, dialer_proxy_edges) =
        extract_dialer_proxy_topology(&all_proxies, &all_proxy_providers, &all_groups);
    let proxy_provider_keys: Vec<String> = all_proxy_providers
        .keys()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .collect();
    if !all_proxy_providers.is_empty() {
        output_root.insert(
            Value::from("proxy-providers"),
            Value::Mapping(all_proxy_providers),
        );
    }
    output_root.insert(
        Value::from("proxy-groups"),
        Value::Sequence(all_groups.clone()),
    );
    if !all_rule_providers.is_empty() {
        output_root.insert(
            Value::from("rule-providers"),
            Value::Mapping(all_rule_providers),
        );
    }
    output_root.insert(
        Value::from("rules"),
        Value::Sequence(final_rules.iter().cloned().map(Value::from).collect()),
    );

    let yaml = serde_yaml_ng::to_string(&Value::Mapping(output_root))
        .map_err(|e| t!("config.composer.synthesizeRuntimeFailed", e = e))?;

    let proxy_names = extract_trimmed_names(&all_proxies);
    let group_names_vec = extract_trimmed_names(&all_groups);
    let mut synthetic_groups = Vec::new();
    if primary_host_idx.is_none() {
        synthetic_groups.push(SyntheticGroup {
            name: main_group.clone(),
            kind: "primary".to_string(),
            profile_id: None,
            label: None,
        });
    }
    for bucket in &buckets {
        if let Some(dedicated) = &bucket.dedicated_group_name {
            synthetic_groups.push(SyntheticGroup {
                name: dedicated.clone(),
                kind: "dedicated".to_string(),
                profile_id: Some(bucket.profile_id.clone()),
                label: Some(bucket.label.clone()),
            });
        }
    }
    let group_members = extract_group_members_map(&all_groups);
    let profile_rules_by_target = extract_profile_rules_by_target(&rule_origins);
    let localized_warnings = diagnostics::localize_diagnostics(&source_diagnostics);
    let topology = build_topology(
        source_symbols,
        main_group,
        proxy_names,
        group_names_vec,
        synthetic_groups.clone(),
        proxy_provider_keys,
        group_members,
        profile_rules_by_target,
        proxy_dialer_proxies,
        provider_dialer_proxies,
        dialer_proxy_edges,
        source_diagnostics,
    );

    Ok(ComposeOutput {
        yaml,
        diagnostics: ComposeDiagnostics {
            source_count: sources.len(),
            proxy_count: all_proxies.len(),
            group_count: all_groups.len(),
            rule_count: final_rules.len(),
            renames,
            multi_full_warning: full_indices.len() >= 2,
            synthetic_groups,
            warnings: localized_warnings,
        },
        rule_origins,
        topology,
    })
}

fn assemble_primary_preserving_topology(
    host_idx: usize,
    host_root_map: &Mapping,
    buckets: &[SourceBucket],
    all_groups: &mut Vec<Value>,
    final_rules: &mut Vec<String>,
    rule_origins: &mut Vec<ComposedRuleOrigin>,
) {
    let attach_targets: HashSet<String> = find_primary_attach_selectors(host_root_map)
        .into_iter()
        .map(|target| {
            buckets[host_idx]
                .group_map
                .get(&target)
                .cloned()
                .unwrap_or(target)
        })
        .collect();

    let extra_group_names: Vec<String> = buckets
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != host_idx)
        .filter_map(|(_, b)| b.dedicated_group_name.clone())
        .collect();

    for mut group_val in buckets[host_idx].proxy_groups.clone() {
        let is_target = group_val
            .as_mapping()
            .and_then(|m| m.get(Value::from("name")))
            .and_then(Value::as_str)
            .is_some_and(|name| attach_targets.contains(name));
        if is_target {
            if let Some(group_map) = group_val.as_mapping_mut() {
                append_unique_members(group_map, &extra_group_names);
            }
        }
        all_groups.push(group_val);
    }

    for (idx, bucket) in buckets.iter().enumerate() {
        if idx != host_idx {
            all_groups.extend(bucket.proxy_groups.iter().cloned());
        }
    }

    for line in &buckets[host_idx].rules {
        final_rules.push(line.clone());
        rule_origins.push(ComposedRuleOrigin {
            line: line.clone(),
            source_profile_id: Some(buckets[host_idx].profile_id.clone()),
            source_profile_name: Some(buckets[host_idx].label.clone()),
        });
    }
}

fn assemble_synthetic_entry_topology(
    buckets: &[SourceBucket],
    options: &ComposeOptions,
    has_any_nodes: bool,
    all_groups: &mut Vec<Value>,
    final_rules: &mut Vec<String>,
    rule_origins: &mut Vec<ComposedRuleOrigin>,
) {
    let mut top_members: Vec<String> = Vec::new();
    if options.include_auto_group && has_any_nodes {
        top_members.push(options.auto_group_name.clone());
    }
    for bucket in buckets {
        if let Some(exit_group) = identify_bucket_exit_group(bucket) {
            if !top_members.contains(&exit_group) {
                top_members.push(exit_group);
            }
        }
    }
    if !top_members.iter().any(|m| m == "DIRECT") {
        top_members.push("DIRECT".to_string());
    }

    let mut primary_group = Mapping::new();
    primary_group.insert(
        Value::from("name"),
        Value::from(options.primary_group_name.as_str()),
    );
    primary_group.insert(Value::from("type"), Value::from("select"));
    primary_group.insert(
        Value::from("proxies"),
        Value::Sequence(top_members.into_iter().map(Value::from).collect()),
    );
    all_groups.push(Value::Mapping(primary_group));

    if options.include_auto_group && has_any_nodes {
        let mut auto_group = Mapping::new();
        auto_group.insert(
            Value::from("name"),
            Value::from(options.auto_group_name.as_str()),
        );
        auto_group.insert(Value::from("type"), Value::from("url-test"));
        auto_group.insert(Value::from("include-all"), Value::from(true));
        if options.info_node_filter.enabled {
            auto_group.insert(
                Value::from("exclude-filter"),
                Value::from(options.info_node_filter.exclude_filter_regex()),
            );
        }
        auto_group.insert(Value::from("url"), Value::from(options.probe_url.as_str()));
        auto_group.insert(Value::from("interval"), Value::from(DEFAULT_PROBE_INTERVAL));
        auto_group.insert(
            Value::from("tolerance"),
            Value::from(DEFAULT_PROBE_TOLERANCE),
        );
        all_groups.push(Value::Mapping(auto_group));
    }

    for bucket in buckets {
        all_groups.extend(bucket.proxy_groups.iter().cloned());
    }

    for bucket in buckets {
        if bucket.mode != CompositionSourceMode::Full {
            continue;
        }
        for line in &bucket.rules {
            if is_terminal_match_rule(line) {
                continue;
            }
            final_rules.push(line.clone());
            rule_origins.push(ComposedRuleOrigin {
                line: line.clone(),
                source_profile_id: Some(bucket.profile_id.clone()),
                source_profile_name: Some(bucket.label.clone()),
            });
        }
    }
    let match_line = format!("MATCH,{}", options.primary_group_name);
    final_rules.push(match_line.clone());
    rule_origins.push(ComposedRuleOrigin {
        line: match_line,
        source_profile_id: None,
        source_profile_name: None,
    });
}

fn apply_info_node_filter_to_root(root: &mut Mapping, filter: &InfoNodeFilter) -> bool {
    if !filter.enabled {
        return false;
    }
    let mut changed = false;
    let mut dropped: HashSet<String> = HashSet::new();

    if let Some(proxies) = root
        .get_mut(Value::from("proxies"))
        .and_then(Value::as_sequence_mut)
    {
        let before = proxies.len();
        proxies.retain(|proxy| {
            let Some(map) = proxy.as_mapping() else {
                return true;
            };
            let Some(name) = map
                .get(Value::from("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                return true;
            };
            if filter.matches(name) {
                dropped.insert(name.to_string());
                false
            } else {
                true
            }
        });
        if proxies.len() != before {
            changed = true;
        }
    }

    if dropped.is_empty() {
        changed |= apply_provider_exclude_filter(root, filter);
        return changed;
    }

    if let Some(proxies) = root
        .get_mut(Value::from("proxies"))
        .and_then(Value::as_sequence_mut)
    {
        for proxy in proxies.iter_mut() {
            if let Some(map) = proxy.as_mapping_mut() {
                changed |= remove_dropped_target_key(map, "dialer-proxy", &dropped);
            }
        }
    }

    if let Some(groups) = root
        .get_mut(Value::from("proxy-groups"))
        .and_then(Value::as_sequence_mut)
    {
        for group in groups.iter_mut() {
            let Some(map) = group.as_mapping_mut() else {
                continue;
            };
            changed |= remove_dropped_target_key(map, "dialer-proxy", &dropped);
            let mut became_empty = false;
            if let Some(seq) = map
                .get_mut(Value::from("proxies"))
                .and_then(Value::as_sequence_mut)
            {
                let before = seq.len();
                seq.retain(|item| {
                    item.as_str()
                        .map(str::trim)
                        .is_none_or(|name| !dropped.contains(name))
                });
                if seq.len() != before {
                    changed = true;
                }
                became_empty = before > 0 && seq.is_empty();
            }
            if became_empty {
                if group_has_effective_other_sources(map) {
                    map.remove(Value::from("proxies"));
                } else {
                    map.insert(
                        Value::from("proxies"),
                        Value::Sequence(vec![Value::from("DIRECT")]),
                    );
                }
                changed = true;
            }
        }
    }

    if let Some(providers) = root
        .get_mut(Value::from("proxy-providers"))
        .and_then(Value::as_mapping_mut)
    {
        for provider in providers.values_mut() {
            let Some(map) = provider.as_mapping_mut() else {
                continue;
            };
            changed |= remove_dropped_target_key(map, "proxy", &dropped);
            if let Some(override_map) = map
                .get_mut(Value::from("override"))
                .and_then(Value::as_mapping_mut)
            {
                changed |= remove_dropped_target_key(override_map, "dialer-proxy", &dropped);
            }
        }
    }

    if let Some(providers) = root
        .get_mut(Value::from("rule-providers"))
        .and_then(Value::as_mapping_mut)
    {
        for provider in providers.values_mut() {
            if let Some(map) = provider.as_mapping_mut() {
                changed |= remove_dropped_target_key(map, "proxy", &dropped);
            }
        }
    }

    let main_group = root_main_group(root);
    let mut dropped_terminal_match = false;
    if let Some(rules) = root
        .get_mut(Value::from("rules"))
        .and_then(Value::as_sequence_mut)
    {
        let (rules_changed, dropped_terminal) = prune_rule_sequence(rules, &dropped);
        changed |= rules_changed;
        dropped_terminal_match = dropped_terminal;
    }
    if dropped_terminal_match {
        let has_terminal = root
            .get(Value::from("rules"))
            .and_then(Value::as_sequence)
            .is_some_and(|rules| {
                rules
                    .iter()
                    .filter_map(Value::as_str)
                    .any(is_terminal_match_rule)
            });
        if !has_terminal {
            if let Some(rules) = root
                .get_mut(Value::from("rules"))
                .and_then(Value::as_sequence_mut)
            {
                rules.push(Value::from(format!("MATCH,{main_group}")));
                changed = true;
            }
        }
    }

    if let Some(sub_rules) = root
        .get_mut(Value::from("sub-rules"))
        .and_then(Value::as_mapping_mut)
    {
        for seq_val in sub_rules.values_mut() {
            let Some(seq) = seq_val.as_sequence_mut() else {
                continue;
            };
            let (seq_changed, dropped_terminal) = prune_rule_sequence(seq, &dropped);
            if seq_changed {
                changed = true;
            }
            if dropped_terminal
                && !seq
                    .iter()
                    .filter_map(Value::as_str)
                    .any(is_terminal_match_rule)
            {
                seq.push(Value::from(format!("MATCH,{main_group}")));
                changed = true;
            }
        }
    }

    changed |= apply_provider_exclude_filter(root, filter);
    changed
}

fn remove_dropped_target_key(map: &mut Mapping, key: &str, dropped: &HashSet<String>) -> bool {
    let remove = map
        .get(Value::from(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|target| dropped.contains(target));
    if remove {
        map.remove(Value::from(key));
    }
    remove
}

fn group_has_effective_other_sources(map: &Mapping) -> bool {
    [
        "include-all",
        "include-all-proxies",
        "include-all-providers",
    ]
    .iter()
    .any(|key| map.get(Value::from(*key)).and_then(Value::as_bool) == Some(true))
        || map
            .get(Value::from("use"))
            .and_then(Value::as_sequence)
            .is_some_and(|seq| !seq.is_empty())
}

fn prune_rule_sequence(rules: &mut Vec<Value>, dropped: &HashSet<String>) -> (bool, bool) {
    let before = rules.len();
    let mut dropped_terminal = false;
    rules.retain(|value| {
        let Some(line) = value
            .as_str()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        else {
            return true;
        };
        let Some(target) = rule_target_name(line) else {
            return true;
        };
        if dropped.contains(&target) {
            if is_terminal_match_rule(line) {
                dropped_terminal = true;
            }
            false
        } else {
            true
        }
    });
    (rules.len() != before, dropped_terminal)
}

fn apply_provider_exclude_filter(root: &mut Mapping, filter: &InfoNodeFilter) -> bool {
    let Some(providers) = root
        .get_mut(Value::from("proxy-providers"))
        .and_then(Value::as_mapping_mut)
    else {
        return false;
    };
    let filter_regex = filter.exclude_filter_regex();
    let mut changed = false;
    for provider in providers.values_mut() {
        let Some(map) = provider.as_mapping_mut() else {
            continue;
        };
        let existing = map
            .get(Value::from("exclude-filter"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|expr| !expr.is_empty());
        let combined = match existing {
            Some(expr) => format!("{filter_regex}|(?:{expr})"),
            None => filter_regex.clone(),
        };
        if existing != Some(combined.as_str()) {
            map.insert(Value::from("exclude-filter"), Value::from(combined));
            changed = true;
        }
    }
    changed
}

fn rule_target_name(line: &str) -> Option<String> {
    let fields = split_top_level_fields(line.trim());
    let rule_type = fields.first()?.trim().to_ascii_uppercase();
    let target = if rule_type == "MATCH" || rule_type == "FINAL" {
        fields.get(1)?
    } else {
        fields.get(2)?
    };
    let target = target.trim();
    (!target.is_empty()).then(|| target.to_string())
}

fn root_main_group(root: &Mapping) -> String {
    let group_map: HashMap<String, String> = root
        .get(Value::from("proxy-groups"))
        .and_then(Value::as_sequence)
        .map(|groups| {
            groups
                .iter()
                .filter_map(|group| {
                    group
                        .as_mapping()
                        .and_then(|map| map.get(Value::from("name")))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(|name| (name.to_string(), name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    resolve_main_group(root, &group_map)
}

fn parse_source_root(src: &SourceInput<'_>) -> Result<Mapping, String> {
    let root: Value = serde_yaml_ng::from_str(src.raw_yaml).map_err(|e| {
        t!(
            "config.composer.parseYamlForProfileFailed",
            label = src.label,
            e = e
        )
    })?;
    root.as_mapping().cloned().ok_or_else(|| {
        t!(
            "config.composer.profileYamlRootNotMappingLabel",
            label = src.label
        )
    })
}

fn reject_sub_rules(root_map: &Mapping, label: &str) -> Result<(), String> {
    if let Some(sub_rules) = root_map.get(Value::from("sub-rules")) {
        let non_empty = sub_rules
            .as_mapping()
            .map_or(!sub_rules.is_null(), |m| !m.is_empty());
        if non_empty {
            return Err(t!("config.composer.subRulesUnsupported", label = label));
        }
    }
    if let Some(rules) = root_map
        .get(Value::from("rules"))
        .and_then(Value::as_sequence)
    {
        for value in rules {
            if let Some(line) = value.as_str() {
                if rule_contains_sub_rule(line) {
                    return Err(t!("config.composer.subRuleUnsupported", label = label));
                }
            }
        }
    }
    Ok(())
}

fn rule_contains_sub_rule(line: &str) -> bool {
    let fields = split_top_level_fields(line.trim());
    let first = fields.first().map(|s| s.trim().to_ascii_uppercase());
    if first.as_deref() == Some("SUB-RULE") {
        return true;
    }
    if matches!(first.as_deref(), Some("AND" | "OR" | "NOT")) {
        if let Some(expr) = fields.get(1) {
            if expr.to_ascii_uppercase().contains("SUB-RULE,") {
                return true;
            }
        }
    }
    false
}

fn build_source_bucket(
    parsed: &ParsedSource<'_>,
    used_proxy_names: &mut HashSet<String>,
    used_proxy_providers: &mut HashSet<String>,
    used_rule_providers: &mut HashSet<String>,
    renames: &mut Vec<ComposeRename>,
) -> Result<SourceBucket, String> {
    let src = parsed.input;
    let root_map = &parsed.root_map;

    let mut proxy_map: HashMap<String, String> = HashMap::new();
    let mut group_map: HashMap<String, String> = HashMap::new();
    let mut proxy_provider_map: HashMap<String, String> = HashMap::new();
    let mut rule_provider_map: HashMap<String, String> = HashMap::new();

    // 1. Proxies: allocate unique names first.
    let raw_proxies = root_map
        .get(Value::from("proxies"))
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default();
    let mut proxies: Vec<Value> = Vec::with_capacity(raw_proxies.len());
    let mut proxy_names: Vec<String> = Vec::with_capacity(raw_proxies.len());
    let mut proxy_types: HashMap<String, String> = HashMap::new();

    for mut proxy_val in raw_proxies {
        let Some(proxy_map_val) = proxy_val.as_mapping_mut() else {
            continue;
        };
        let Some(orig_name) = proxy_map_val
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
        else {
            continue;
        };
        let new_name = allocate_unique_name(
            &orig_name,
            src.label,
            used_proxy_names,
            false,
            Some((renames, "proxy", src.profile_id, src.label)),
        );
        if new_name != orig_name {
            proxy_map_val.insert(Value::from("name"), Value::from(new_name.as_str()));
        }
        proxy_map
            .entry(orig_name)
            .or_insert_with(|| new_name.clone());
        let ptype = proxy_map_val
            .get(Value::from("type"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        proxy_types.insert(new_name.clone(), ptype);
        proxy_names.push(new_name);
        proxies.push(proxy_val);
    }

    // 2. Proxy groups (Full sources only): allocate unique names in shared proxy/group namespace.
    let raw_groups = if src.mode == CompositionSourceMode::Full {
        root_map
            .get(Value::from("proxy-groups"))
            .and_then(Value::as_sequence)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut proxy_groups: Vec<Value> = Vec::with_capacity(raw_groups.len());
    for mut group_val in raw_groups {
        let Some(group_mapping) = group_val.as_mapping_mut() else {
            continue;
        };
        let Some(orig_name) = group_mapping
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
        else {
            continue;
        };
        let new_name = allocate_unique_name(
            &orig_name,
            src.label,
            used_proxy_names,
            false,
            Some((renames, "group", src.profile_id, src.label)),
        );
        if new_name != orig_name {
            group_mapping.insert(Value::from("name"), Value::from(new_name.as_str()));
        }
        group_map
            .entry(orig_name)
            .or_insert_with(|| new_name.clone());
        proxy_groups.push(group_val);
    }

    // 3. Proxy providers (all sources): isolate cache paths & allocate unique safe names.
    let mut proxy_providers: Vec<(String, Value)> = Vec::new();
    if let Some(pp_map) = root_map
        .get(Value::from("proxy-providers"))
        .and_then(Value::as_mapping)
    {
        for (k, v) in pp_map {
            let Some(orig_key) = k.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let safe_base = sanitize_provider_key(orig_key);
            let new_key = allocate_unique_name(
                &safe_base,
                src.label,
                used_proxy_providers,
                true,
                Some((renames, "proxy-provider", src.profile_id, src.label)),
            );
            let mut provider_val = v.clone();
            if let Some(provider_map) = provider_val.as_mapping_mut() {
                let isolated = isolated_provider_path(src.profile_id, "pp", orig_key, provider_map);
                provider_map.insert(Value::from("path"), Value::from(isolated));
            }
            proxy_provider_map.insert(orig_key.to_string(), new_key.clone());
            proxy_providers.push((new_key, provider_val));
        }
    }

    // 4. Rule providers (Full sources only): isolate cache paths & allocate unique safe names.
    let mut rule_providers: Vec<(String, Value)> = Vec::new();
    if src.mode == CompositionSourceMode::Full {
        if let Some(rp_map) = root_map
            .get(Value::from("rule-providers"))
            .and_then(Value::as_mapping)
        {
            for (k, v) in rp_map {
                let Some(orig_key) = k.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let safe_base = sanitize_provider_key(orig_key);
                let new_key = allocate_unique_name(
                    &safe_base,
                    src.label,
                    used_rule_providers,
                    true,
                    Some((renames, "rule-provider", src.profile_id, src.label)),
                );
                let mut provider_val = v.clone();
                if let Some(provider_map) = provider_val.as_mapping_mut() {
                    let isolated =
                        isolated_provider_path(src.profile_id, "rp", orig_key, provider_map);
                    provider_map.insert(Value::from("path"), Value::from(isolated));
                }
                rule_provider_map.insert(orig_key.to_string(), new_key.clone());
                rule_providers.push((new_key, provider_val));
            }
        }
    }

    let lookup_target = |orig: &str| -> String {
        group_map
            .get(orig)
            .or_else(|| proxy_map.get(orig))
            .cloned()
            .unwrap_or_else(|| orig.to_string())
    };

    // 5. Remap references inside `proxies` (`dialer-proxy`).
    for proxy_val in &mut proxies {
        if let Some(map) = proxy_val.as_mapping_mut() {
            remap_optional_target_key(map, "dialer-proxy", &lookup_target);
        }
    }

    // 6. Remap references inside `proxy-providers` (`proxy` and `override.dialer-proxy`).
    for (_, provider_val) in &mut proxy_providers {
        if let Some(map) = provider_val.as_mapping_mut() {
            remap_optional_target_key(map, "proxy", &lookup_target);
            if let Some(override_map) = map
                .get_mut(Value::from("override"))
                .and_then(Value::as_mapping_mut)
            {
                remap_optional_target_key(override_map, "dialer-proxy", &lookup_target);
            }
        }
    }

    // 7. Remap references inside `rule-providers` (`proxy`).
    for (_, provider_val) in &mut rule_providers {
        if let Some(map) = provider_val.as_mapping_mut() {
            remap_optional_target_key(map, "proxy", &lookup_target);
        }
    }

    // 8. Remap references & isolate `include-all*` inside `proxy-groups`.
    let source_provider_keys: Vec<String> =
        proxy_providers.iter().map(|(k, _)| k.clone()).collect();
    for group_val in &mut proxy_groups {
        let Some(group_map_mut) = group_val.as_mapping_mut() else {
            continue;
        };
        let group_display = group_map_mut
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        // Remap explicit `proxies[*]`
        if let Some(seq) = group_map_mut
            .get_mut(Value::from("proxies"))
            .and_then(Value::as_sequence_mut)
        {
            for item in seq.iter_mut() {
                if let Some(name) = item.as_str().map(str::trim) {
                    let mapped = lookup_target(name);
                    if mapped != name {
                        *item = Value::from(mapped);
                    }
                }
            }
        }

        // Remap explicit `use[*]`
        if let Some(seq) = group_map_mut
            .get_mut(Value::from("use"))
            .and_then(Value::as_sequence_mut)
        {
            for item in seq.iter_mut() {
                if let Some(name) = item.as_str().map(str::trim) {
                    if let Some(mapped) = proxy_provider_map.get(name) {
                        *item = Value::from(mapped.as_str());
                    }
                }
            }
        }

        remap_optional_target_key(group_map_mut, "dialer-proxy", &lookup_target);

        // Source-local isolation for `include-all` / `include-all-proxies` / `include-all-providers`.
        isolate_include_all_for_source(
            group_map_mut,
            src.label,
            &group_display,
            &proxy_names,
            &proxy_types,
            &source_provider_keys,
        )?;
    }

    // 9. Remap rules (Full sources only) with parenthesis-aware lexer.
    let mut rules: Vec<String> = Vec::new();
    if src.mode == CompositionSourceMode::Full {
        if let Some(raw_rules) = root_map
            .get(Value::from("rules"))
            .and_then(Value::as_sequence)
        {
            for value in raw_rules {
                let Some(line) = value.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let rewritten = remap_rule_line(line, &lookup_target, &rule_provider_map);
                rules.push(rewritten);
            }
        }
    }

    Ok(SourceBucket {
        profile_id: src.profile_id.to_string(),
        label: src.label.to_string(),
        mode: src.mode,
        proxies,
        proxy_names,
        proxy_groups,
        proxy_providers,
        rule_providers,
        rules,
        proxy_map,
        group_map,
        dedicated_group_name: None,
    })
}

fn extract_trimmed_names(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| {
            item.as_mapping()
                .and_then(|m| m.get(Value::from("name")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
        })
        .collect()
}

fn dedupe_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn extract_provider_keys(root: &Mapping) -> Vec<String> {
    let Some(providers) = root
        .get(Value::from("proxy-providers"))
        .and_then(Value::as_mapping)
    else {
        return Vec::new();
    };
    dedupe_preserve_order(
        providers
            .keys()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    )
}

fn extract_group_members_map(groups: &[Value]) -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    for group in groups {
        let Some(group_map) = group.as_mapping() else {
            continue;
        };
        let Some(name) = group_map
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let members = group_map
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
            .map(|seq| {
                seq.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|member| !member.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        map.insert(name.to_string(), members);
    }
    map
}

fn extract_profile_rules_by_target(
    rule_origins: &[ComposedRuleOrigin],
) -> BTreeMap<String, Vec<ProfileRuleEntry>> {
    let mut map: BTreeMap<String, Vec<ProfileRuleEntry>> = BTreeMap::new();
    for origin in rule_origins {
        let line = origin.line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields = split_top_level_fields(line);
        if fields.len() < 2 {
            continue;
        }
        let rule_type = fields[0].trim().to_ascii_uppercase();
        let (condition, target, modifiers_start) = if rule_type == "MATCH" || rule_type == "FINAL" {
            (fields[0].trim().to_string(), fields[1].trim(), 2usize)
        } else if fields.len() < 3 {
            continue;
        } else {
            (
                format!("{},{}", fields[0].trim(), fields[1].trim()),
                fields[2].trim(),
                3usize,
            )
        };
        if target.is_empty() {
            continue;
        }
        let modifiers = fields[modifiers_start..]
            .iter()
            .map(|m| m.trim())
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .collect();
        map.entry(target.to_string())
            .or_default()
            .push(ProfileRuleEntry {
                condition,
                modifiers,
            });
    }
    map
}

#[allow(clippy::too_many_arguments)]
fn build_topology(
    sources: HashMap<String, SourceSymbols>,
    main_group: String,
    proxy_names: Vec<String>,
    group_names_vec: Vec<String>,
    synthetic_groups: Vec<SyntheticGroup>,
    proxy_provider_keys: Vec<String>,
    group_members: BTreeMap<String, Vec<String>>,
    profile_rules_by_target: BTreeMap<String, Vec<ProfileRuleEntry>>,
    proxy_dialer_proxies: BTreeMap<String, String>,
    provider_dialer_proxies: BTreeMap<String, String>,
    dialer_proxy_edges: BTreeMap<String, Vec<String>>,
    source_diagnostics: Vec<Diagnostic>,
) -> ComposedTopology {
    let static_nodes = dedupe_preserve_order(proxy_names);
    let proxy_provider_keys = dedupe_preserve_order(proxy_provider_keys);
    let has_proxy_providers = !proxy_provider_keys.is_empty();
    let group_names: HashSet<String> = group_names_vec.into_iter().collect();
    let mut valid_targets = builtin_target_set();
    valid_targets.extend(static_nodes.iter().cloned());
    valid_targets.extend(group_names.iter().cloned());
    ComposedTopology {
        main_group,
        sources,
        group_names,
        valid_targets,
        synthetic_groups,
        static_nodes,
        has_proxy_providers,
        proxy_provider_keys,
        group_members,
        profile_rules_by_target,
        proxy_dialer_proxies,
        provider_dialer_proxies,
        dialer_proxy_edges,
        source_diagnostics,
    }
}

fn describe_dialer_proxy_ref(group_ref: &GroupTargetRef) -> String {
    match group_ref {
        GroupTargetRef::Policy { id } => id.clone(),
        GroupTargetRef::MainGroup => "mainGroup".to_string(),
        GroupTargetRef::ProfileDefault { profile_id } => format!("{profile_id} (default)"),
        GroupTargetRef::ProfileGroup { profile_id, group } => format!("{profile_id}:{group}"),
    }
}

fn resolve_source_dialer_proxy(
    target_ref: &GroupTargetRef,
    source_symbols: &HashMap<String, SourceSymbols>,
    main_group: &str,
    policy_names: &BTreeMap<String, String>,
) -> Option<String> {
    match target_ref {
        GroupTargetRef::MainGroup => {
            let trimmed = main_group.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        GroupTargetRef::ProfileDefault { profile_id } => source_symbols
            .get(profile_id)
            .and_then(|s| s.exit_group.clone()),
        GroupTargetRef::ProfileGroup { profile_id, group } => source_symbols
            .get(profile_id)
            .filter(|s| s.mode == CompositionSourceMode::Full)
            .and_then(|s| s.group_map.get(group.trim()).cloned()),
        GroupTargetRef::Policy { id } => policy_names.get(id).cloned(),
    }
}

fn inject_source_dialer_proxy(bucket: &mut SourceBucket, target: &str) -> usize {
    let mut overwritten = 0usize;
    let key = Value::from("dialer-proxy");
    let override_key = Value::from("override");
    for proxy_val in &mut bucket.proxies {
        if let Some(map) = proxy_val.as_mapping_mut() {
            if let Some(existing) = map.get(&key).and_then(Value::as_str).map(str::trim) {
                if !existing.is_empty() && existing != target {
                    overwritten += 1;
                }
            }
            map.insert(key.clone(), Value::from(target));
        }
    }
    for (_, provider_val) in &mut bucket.proxy_providers {
        if let Some(map) = provider_val.as_mapping_mut() {
            let override_entry = map
                .entry(override_key.clone())
                .or_insert_with(|| Value::Mapping(Mapping::new()));
            if !override_entry.is_mapping() {
                *override_entry = Value::Mapping(Mapping::new());
            }
            if let Some(override_map) = override_entry.as_mapping_mut() {
                if let Some(existing) = override_map
                    .get(&key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                {
                    if !existing.is_empty() && existing != target {
                        overwritten += 1;
                    }
                }
                override_map.insert(key.clone(), Value::from(target));
            }
        }
    }
    overwritten
}

type DialerTopologyMaps = (
    BTreeMap<String, String>,
    BTreeMap<String, String>,
    BTreeMap<String, Vec<String>>,
);

fn extract_dialer_proxy_topology(
    proxies: &[Value],
    proxy_providers: &Mapping,
    groups: &[Value],
) -> DialerTopologyMaps {
    let mut proxy_dialers: BTreeMap<String, String> = BTreeMap::new();
    for proxy in proxies {
        let Some(map) = proxy.as_mapping() else {
            continue;
        };
        let Some(name) = map
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if let Some(dialer) = map
            .get(Value::from("dialer-proxy"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            proxy_dialers.insert(name.to_string(), dialer.to_string());
        }
    }

    let mut provider_dialers: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in proxy_providers {
        let Some(name) = k.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if let Some(dialer) = v
            .as_mapping()
            .and_then(|m| m.get(Value::from("override")))
            .and_then(Value::as_mapping)
            .and_then(|o| o.get(Value::from("dialer-proxy")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            provider_dialers.insert(name.to_string(), dialer.to_string());
        }
    }

    let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for group in groups {
        let Some(map) = group.as_mapping() else {
            continue;
        };
        let Some(gname) = map
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let mut targets: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        if let Some(self_dialer) = map
            .get(Value::from("dialer-proxy"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if seen.insert(self_dialer.to_string()) {
                targets.push(self_dialer.to_string());
            }
        }
        if let Some(members) = map.get(Value::from("proxies")).and_then(Value::as_sequence) {
            for member in members {
                if let Some(mname) = member.as_str().map(str::trim) {
                    if let Some(dialer) = proxy_dialers.get(mname) {
                        if seen.insert(dialer.clone()) {
                            targets.push(dialer.clone());
                        }
                    }
                }
            }
        }
        if let Some(uses) = map.get(Value::from("use")).and_then(Value::as_sequence) {
            for u in uses {
                if let Some(pname) = u.as_str().map(str::trim) {
                    if let Some(dialer) = provider_dialers.get(pname) {
                        if seen.insert(dialer.clone()) {
                            targets.push(dialer.clone());
                        }
                    }
                }
            }
        }
        if !targets.is_empty() {
            edges.insert(gname.to_string(), targets);
        }
    }

    (proxy_dialers, provider_dialers, edges)
}

/// Resolve the effective main egress group of a single full source.
///
/// Honors explicit non-builtin `MATCH`/`FINAL` targets (including `url-test`/`fallback`/
/// `load-balance` groups) before falling back to the first `select` group, matching
/// `identify_bucket_exit_group` so `GlobalMain`, `ProfileDefault`, and synthetic `PROXY`
/// members agree on every topology.
fn resolve_main_group(root_map: &Mapping, group_map: &HashMap<String, String>) -> String {
    let chosen = identify_root_exit_group(root_map)
        .or_else(|| find_primary_attach_selectors(root_map).into_iter().next())
        .unwrap_or_else(|| "DIRECT".to_string());
    group_map.get(&chosen).cloned().unwrap_or(chosen)
}

fn identify_root_exit_group(root_map: &Mapping) -> Option<String> {
    let groups = root_map
        .get(Value::from("proxy-groups"))
        .and_then(Value::as_sequence)?;
    let group_names: Vec<(String, String)> = groups
        .iter()
        .filter_map(|group| {
            let map = group.as_mapping()?;
            let name = map.get(Value::from("name"))?.as_str()?.trim();
            let gtype = map
                .get(Value::from("type"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() || is_builtin_target(name) {
                return None;
            }
            Some((name.to_string(), gtype.to_string()))
        })
        .collect();
    if let Some(rules) = root_map
        .get(Value::from("rules"))
        .and_then(Value::as_sequence)
    {
        for line in rules.iter().rev().filter_map(Value::as_str) {
            if let Some(target) = terminal_match_target(line) {
                if group_names.iter().any(|(name, _)| name == &target) {
                    return Some(target);
                }
                break;
            }
        }
    }
    group_names
        .iter()
        .find(|(_, gtype)| gtype == "select")
        .map(|(name, _)| name.clone())
        .or_else(|| group_names.first().map(|(name, _)| name.clone()))
}

fn isolate_include_all_for_source(
    group_map: &mut Mapping,
    source_label: &str,
    group_name: &str,
    source_proxy_names: &[String],
    source_proxy_types: &HashMap<String, String>,
    source_provider_keys: &[String],
) -> Result<(), String> {
    let inc_all = group_map
        .remove(Value::from("include-all"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let inc_proxies = group_map
        .remove(Value::from("include-all-proxies"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let inc_providers = group_map
        .remove(Value::from("include-all-providers"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if !inc_all && !inc_proxies && !inc_providers {
        return Ok(());
    }

    let filter_str = group_map
        .get(Value::from("filter"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let exclude_filter_str = group_map
        .get(Value::from("exclude-filter"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let exclude_type_str = group_map
        .get(Value::from("exclude-type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if inc_all || inc_proxies {
        let filter_re =
            compile_group_regex(filter_str.as_deref(), "filter", source_label, group_name)?;
        let exclude_re = compile_group_regex(
            exclude_filter_str.as_deref(),
            "exclude-filter",
            source_label,
            group_name,
        )?;
        let excluded_types: HashSet<String> = exclude_type_str
            .as_deref()
            .map(|raw| {
                raw.split('|')
                    .map(|part| part.trim().to_ascii_lowercase())
                    .filter(|part| !part.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let matched: Vec<String> = source_proxy_names
            .iter()
            .filter(|name| {
                if let Some(ref re) = filter_re {
                    if !re.is_match(name) {
                        return false;
                    }
                }
                if let Some(ref re) = exclude_re {
                    if re.is_match(name) {
                        return false;
                    }
                }
                if !excluded_types.is_empty() {
                    if let Some(ptype) = source_proxy_types.get(*name) {
                        if excluded_types.contains(&ptype.to_ascii_lowercase()) {
                            return false;
                        }
                    }
                }
                true
            })
            .cloned()
            .collect();

        append_unique_members(group_map, &matched);
    }

    if (inc_all || inc_providers) && !source_provider_keys.is_empty() {
        append_unique_key_list(group_map, "use", source_provider_keys);
    }

    // Ensure the resulting group is valid in Mihomo even if filters matched 0 static nodes and no providers.
    let has_proxies = group_map
        .get(Value::from("proxies"))
        .and_then(Value::as_sequence)
        .is_some_and(|s| !s.is_empty());
    let has_use = group_map
        .get(Value::from("use"))
        .and_then(Value::as_sequence)
        .is_some_and(|s| !s.is_empty());
    if !has_proxies && !has_use {
        group_map.insert(
            Value::from("proxies"),
            Value::Sequence(vec![Value::from("DIRECT")]),
        );
    }

    // `filter`/`exclude-filter`/`exclude-type` only apply to `use` providers in Mihomo;
    // keep them when `use` is non-empty so dynamic providers remain filtered.
    if !has_use {
        group_map.remove(Value::from("filter"));
        group_map.remove(Value::from("exclude-filter"));
        group_map.remove(Value::from("exclude-type"));
    }

    Ok(())
}

fn compile_group_regex(
    pattern: Option<&str>,
    field: &str,
    source_label: &str,
    group_name: &str,
) -> Result<Option<Regex>, String> {
    let Some(pat) = pattern else {
        return Ok(None);
    };
    Regex::new(pat).map(Some).map_err(|e| {
        t!(
            "config.composer.invalidGroupRegex",
            label = source_label,
            group = group_name,
            field = field,
            e = e
        )
    })
}

fn append_unique_members(group_map: &mut Mapping, additions: &[String]) {
    append_unique_key_list(group_map, "proxies", additions);
}

fn append_unique_key_list(group_map: &mut Mapping, key: &str, additions: &[String]) {
    if additions.is_empty() {
        return;
    }
    if !group_map.contains_key(Value::from(key)) {
        group_map.insert(Value::from(key), Value::Sequence(Vec::new()));
    }
    if let Some(seq) = group_map
        .get_mut(Value::from(key))
        .and_then(Value::as_sequence_mut)
    {
        let mut existing: HashSet<String> = seq
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .collect();
        for name in additions {
            if existing.insert(name.clone()) {
                seq.push(Value::from(name.as_str()));
            }
        }
    }
}

fn remap_optional_target_key<F>(map: &mut Mapping, key: &str, lookup: &F)
where
    F: Fn(&str) -> String,
{
    if let Some(orig) = map
        .get(Value::from(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
    {
        let mapped = lookup(&orig);
        if mapped != orig {
            map.insert(Value::from(key), Value::from(mapped));
        }
    }
}

fn allocate_unique_name(
    original: &str,
    source_label: &str,
    used: &mut HashSet<String>,
    provider_safe: bool,
    rename_log: Option<(&mut Vec<ComposeRename>, &str, &str, &str)>,
) -> String {
    let base = if provider_safe {
        sanitize_provider_key(original)
    } else {
        original.trim().to_string()
    };

    let candidate = if used.insert(base.clone()) {
        base.clone()
    } else {
        let safe_label = if provider_safe {
            sanitize_provider_key(source_label)
        } else {
            source_label.trim().replace([',', '\r', '\n'], " ")
        };
        let suffix_label = if safe_label.is_empty() {
            "src".to_string()
        } else {
            safe_label
        };

        let first_try = truncate_if_needed(format!("{base} @{suffix_label}"), provider_safe);
        if used.insert(first_try.clone()) {
            first_try
        } else {
            let mut n = 2usize;
            loop {
                let next_try =
                    truncate_if_needed(format!("{base} @{suffix_label} #{n}"), provider_safe);
                if used.insert(next_try.clone()) {
                    break next_try;
                }
                n += 1;
            }
        }
    };

    if candidate != original {
        if let Some((renames, kind, profile_id, label)) = rename_log {
            renames.push(ComposeRename {
                kind: kind.to_string(),
                source_profile_id: profile_id.to_string(),
                source_label: label.to_string(),
                original: original.to_string(),
                renamed: candidate.clone(),
            });
        }
    }

    candidate
}

fn truncate_utf8(s: &mut String, max_bytes: usize) {
    let mut cut = s.len().min(max_bytes);
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
}

fn truncate_if_needed(name: String, provider_safe: bool) -> String {
    if !provider_safe || (name.len() <= 200 && is_safe_provider_name(&name)) {
        return name;
    }
    let mut cleaned = sanitize_provider_key(&name);
    if cleaned.len() > 180 {
        let hash = short_sha256(&name);
        truncate_utf8(&mut cleaned, 160);
        cleaned = format!("{cleaned}_{hash}");
    }
    cleaned
}

fn sanitize_provider_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch == '/' || ch == '\\' || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    while out.contains("..") {
        out = out.replace("..", "_");
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "provider".to_string()
    } else if trimmed.len() > 180 {
        let mut s = trimmed.to_string();
        truncate_utf8(&mut s, 160);
        format!("{s}_{}", short_sha256(raw))
    } else {
        trimmed.to_string()
    }
}

/// Deterministic, ASCII-only, traversal-free, <=200-char relative provider cache path.
fn isolated_provider_path(
    profile_id: &str,
    namespace: &str,
    provider_key: &str,
    provider_map: &Mapping,
) -> String {
    let orig_path = provider_map
        .get(Value::from("path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let ext = orig_path
        .rsplit('.')
        .next()
        .filter(|e| {
            !e.is_empty()
                && e.len() <= 8
                && e.chars().all(|c| c.is_ascii_alphanumeric())
                && orig_path.contains('.')
        })
        .unwrap_or("yaml");
    let safe_id: String = profile_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect();
    let id_segment = if safe_id.is_empty() {
        "profile".to_string()
    } else {
        safe_id
    };
    let digest = short_sha256(&format!("{namespace}:{provider_key}:{orig_path}"));
    format!("providers/{id_segment}/{namespace}-{digest}.{ext}")
}

fn short_sha256(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let hex = hex::encode(hasher.finalize());
    hex[..12].to_string()
}

fn build_source_selector_group(
    name: &str,
    proxy_names: &[String],
    provider_keys: &[String],
) -> Value {
    let mut map = Mapping::new();
    map.insert(Value::from("name"), Value::from(name));
    map.insert(Value::from("type"), Value::from("select"));
    if !proxy_names.is_empty() {
        map.insert(
            Value::from("proxies"),
            Value::Sequence(
                proxy_names
                    .iter()
                    .map(|name| Value::from(name.as_str()))
                    .collect(),
            ),
        );
    }
    if !provider_keys.is_empty() {
        map.insert(
            Value::from("use"),
            Value::Sequence(
                provider_keys
                    .iter()
                    .map(|p| Value::from(p.as_str()))
                    .collect(),
            ),
        );
    }
    if proxy_names.is_empty() && provider_keys.is_empty() {
        map.insert(
            Value::from("proxies"),
            Value::Sequence(vec![Value::from("DIRECT")]),
        );
    }
    Value::Mapping(map)
}

/// Find the primary `Full` source's attachable `select` egress group(s) for Primary-Preserving mode.
///
/// Always includes the `MATCH`/`FINAL` target `select` group (or first `select` group fallback).
/// When that group delegates to another rule-targeted `select` group (common in ACL4SSR templates
/// where `MATCH -> 漏网之鱼` delegates to `节点选择`), includes that delegated primary selector too
/// so switching to a `NodesOnly` pool works for both broad proxy rules and fallback traffic.
fn find_primary_attach_selectors(root_map: &Mapping) -> Vec<String> {
    let Some(groups) = root_map
        .get(Value::from("proxy-groups"))
        .and_then(Value::as_sequence)
    else {
        return Vec::new();
    };

    let mut select_members: HashMap<String, Vec<String>> = HashMap::new();
    let mut select_groups: Vec<String> = Vec::new();
    for g in groups {
        let Some(map) = g.as_mapping() else {
            continue;
        };
        let Some(gtype) = map
            .get(Value::from("type"))
            .and_then(Value::as_str)
            .map(str::trim)
        else {
            continue;
        };
        if gtype != "select" {
            continue;
        }
        let Some(name) = map
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .map(str::trim)
        else {
            continue;
        };
        if name.is_empty() || is_builtin_target(name) {
            continue;
        }
        let members = map
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
            .map(|seq| {
                seq.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .collect()
            })
            .unwrap_or_default();
        select_members.insert(name.to_string(), members);
        select_groups.push(name.to_string());
    }

    if select_groups.is_empty() {
        return Vec::new();
    }

    let select_set: HashSet<&str> = select_groups.iter().map(String::as_str).collect();
    let mut match_selector: Option<String> = None;
    let mut rule_target_selectors: HashSet<String> = HashSet::new();

    if let Some(rules) = root_map
        .get(Value::from("rules"))
        .and_then(Value::as_sequence)
    {
        for value in rules {
            let Some(line) = value.as_str() else {
                continue;
            };
            let fields = split_top_level_fields(line.trim());
            let Some(rule_type) = fields.first().map(|s| s.trim().to_ascii_uppercase()) else {
                continue;
            };
            if rule_type == "MATCH" || rule_type == "FINAL" {
                if let Some(target) = fields.get(1).map(|s| s.trim()) {
                    if select_set.contains(target) {
                        match_selector = Some(target.to_string());
                    }
                }
            } else if let Some(target) = fields.get(2).map(|s| s.trim()) {
                if select_set.contains(target) {
                    rule_target_selectors.insert(target.to_string());
                }
            }
        }
    }

    let primary = match_selector.unwrap_or_else(|| select_groups[0].clone());
    let mut targets = vec![primary.clone()];

    // If the MATCH selector references a rule-targeted `select` group (e.g., 漏网之鱼 -> 节点选择),
    // attach to the first such delegated selector as well.
    if let Some(members) = select_members.get(&primary) {
        if let Some(delegated) = members
            .iter()
            .find(|m| *m != &primary && rule_target_selectors.contains(*m))
        {
            targets.push(delegated.clone());
        }
    }

    targets
}

fn identify_bucket_exit_group(bucket: &SourceBucket) -> Option<String> {
    if let Some(ref dedicated) = bucket.dedicated_group_name {
        return Some(dedicated.clone());
    }

    let group_names: Vec<(String, String)> = bucket
        .proxy_groups
        .iter()
        .filter_map(|g| {
            let map = g.as_mapping()?;
            let name = map.get(Value::from("name"))?.as_str()?.trim();
            let gtype = map
                .get(Value::from("type"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() || is_builtin_target(name) {
                return None;
            }
            Some((name.to_string(), gtype.to_string()))
        })
        .collect();

    if group_names.is_empty() {
        return None;
    }

    for line in bucket.rules.iter().rev() {
        if let Some(target) = terminal_match_target(line) {
            if !is_builtin_target(&target) && group_names.iter().any(|(name, _)| name == &target) {
                return Some(target);
            }
            break;
        }
    }

    if let Some((selector, _)) = group_names.iter().find(|(_, gtype)| gtype == "select") {
        return Some(selector.clone());
    }

    group_names.into_iter().next().map(|(name, _)| name)
}

fn is_builtin_target(name: &str) -> bool {
    BUILTIN_TARGETS
        .iter()
        .any(|builtin| builtin.eq_ignore_ascii_case(name.trim()))
}

fn is_terminal_match_rule(line: &str) -> bool {
    terminal_match_target(line).is_some()
}

fn terminal_match_target(line: &str) -> Option<String> {
    let fields = split_top_level_fields(line.trim());
    let rule_type = fields.first()?.trim().to_ascii_uppercase();
    if rule_type == "MATCH" || rule_type == "FINAL" {
        let target = fields.get(1)?.trim();
        if !target.is_empty() {
            return Some(target.to_string());
        }
    }
    None
}

/// Parenthesis-aware top-level comma splitter.
pub(crate) fn split_top_level_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in line.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                fields.push(line[start..idx].trim().to_string());
                start = idx + 1;
            }
            _ => {}
        }
    }
    fields.push(line[start..].trim().to_string());
    fields
}

/// Remap a single Mihomo rule line using parenthesis-aware lexing.
///
/// Handles:
/// - `MATCH,<target>` / `FINAL,<target>`
/// - `RULE-SET,<provider>,<target>[,modifiers...]`
/// - `AND/OR/NOT,(<nested-expr>),<target>[,modifiers...]` (including nested `(RULE-SET,<provider>)`)
/// - Standard rules `<TYPE>,<payload>,<target>[,no-resolve|src...]`
fn remap_rule_line<F>(
    line: &str,
    lookup_target: &F,
    rule_provider_map: &HashMap<String, String>,
) -> String
where
    F: Fn(&str) -> String,
{
    let mut fields = split_top_level_fields(line);
    if fields.len() < 2 {
        return line.to_string();
    }
    let rule_type = fields[0].trim().to_ascii_uppercase();

    if rule_type == "MATCH" || rule_type == "FINAL" {
        let orig = fields[1].trim();
        if !is_builtin_target(orig) {
            fields[1] = lookup_target(orig);
        }
        return fields.join(",");
    }

    if fields.len() < 3 {
        return line.to_string();
    }

    if rule_type == "RULE-SET" {
        let orig_provider = fields[1].trim();
        if let Some(mapped_provider) = rule_provider_map.get(orig_provider) {
            fields[1] = mapped_provider.clone();
        }
    } else if matches!(rule_type.as_str(), "AND" | "OR" | "NOT") {
        fields[1] = rewrite_nested_rule_set_expr(&fields[1], rule_provider_map);
    }

    // Target is field index 2 in Mihomo rules (`TYPE,PAYLOAD,TARGET[,no-resolve|src]`).
    let orig_target = fields[2].trim();
    if !is_builtin_target(orig_target) {
        fields[2] = lookup_target(orig_target);
    }

    fields.join(",")
}

/// Rewrite nested `(RULE-SET,<provider>)` atoms inside logical `AND`/`OR`/`NOT` expressions.
fn rewrite_nested_rule_set_expr(expr: &str, rule_provider_map: &HashMap<String, String>) -> String {
    if rule_provider_map.is_empty() || !expr.contains('(') {
        return expr.to_string();
    }
    let trimmed = expr.trim();
    if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
        return expr.to_string();
    }

    // Check if the outer parentheses wrap the entire expression.
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut depth = 0usize;
    let mut wraps_all = true;
    for ch in inner.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    wraps_all = false;
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    if !wraps_all || depth != 0 {
        return expr.to_string();
    }

    // If inner is a comma-separated list of parenthesized sub-expressions, recurse into each.
    let parts = split_top_level_fields(inner);
    if parts.len() >= 2 {
        let first_upper = parts[0].trim().to_ascii_uppercase();
        if first_upper == "RULE-SET" {
            let mut updated = parts;
            let orig = updated[1].trim();
            if let Some(mapped) = rule_provider_map.get(orig) {
                updated[1] = mapped.clone();
            }
            return format!("({})", updated.join(","));
        }
        if matches!(first_upper.as_str(), "AND" | "OR" | "NOT") {
            let mut updated = parts;
            updated[1] = rewrite_nested_rule_set_expr(&updated[1], rule_provider_map);
            return format!("({})", updated.join(","));
        }
        // Tuple of sibling conditions like `((RULE-SET,foo),(NETWORK,TCP))`.
        let rewritten_parts: Vec<String> = parts
            .into_iter()
            .map(|p| rewrite_nested_rule_set_expr(&p, rule_provider_map))
            .collect();
        return format!("({})", rewritten_parts.join(","));
    }

    format!(
        "({})",
        rewrite_nested_rule_set_expr(inner, rule_provider_map)
    )
}

fn extract_rule_origins(
    yaml: &str,
    profile_id: Option<&str>,
    profile_name: Option<&str>,
) -> Vec<ComposedRuleOrigin> {
    let Ok(root) = serde_yaml_ng::from_str::<Value>(yaml) else {
        return Vec::new();
    };
    root.as_mapping()
        .and_then(|m| m.get(Value::from("rules")))
        .and_then(Value::as_sequence)
        .map(|seq| {
            seq.iter()
                .filter_map(Value::as_str)
                .map(|line| ComposedRuleOrigin {
                    line: line.to_string(),
                    source_profile_id: profile_id.map(ToOwned::to_owned),
                    source_profile_name: profile_name.map(ToOwned::to_owned),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config_engine::is_safe_relative_provider_path;
    use crate::core::policy::filter::INFO_NODE_EXCLUDE_FILTER;

    fn parse_yaml(raw: &str) -> Mapping {
        serde_yaml_ng::from_str::<Value>(raw)
            .unwrap()
            .as_mapping()
            .unwrap()
            .clone()
    }

    fn group_by_name<'a>(root: &'a Mapping, name: &str) -> &'a Mapping {
        root.get(Value::from("proxy-groups"))
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Value::as_mapping)
            .find(|m| m.get(Value::from("name")).and_then(Value::as_str) == Some(name))
            .unwrap_or_else(|| panic!("group {name} not found"))
    }

    fn string_seq(map: &Mapping, key: &str) -> Vec<String> {
        map.get(Value::from(key))
            .and_then(Value::as_sequence)
            .map(|s| {
                s.iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn single_full_source_takes_verbatim_fast_path() {
        let raw = r#"
dns:
  enable: true
  nameserver:
    - https://1.1.1.1/dns-query
proxies:
  - name: "HK 01"
    type: ss
    server: 1.2.3.4
    port: 443
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["HK 01", "DIRECT"]
rules:
  - MATCH,PROXY
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport A",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default(),
        )
        .unwrap();
        assert_eq!(out.yaml, raw);
        assert_eq!(out.topology.main_group, "PROXY");
        assert_eq!(out.diagnostics.source_count, 1);
        assert_eq!(out.diagnostics.proxy_count, 1);
        assert_eq!(out.diagnostics.group_count, 1);
        assert_eq!(out.diagnostics.rule_count, 1);
        assert!(out.diagnostics.renames.is_empty());
    }

    #[test]
    fn single_nodes_only_source_synthesizes_proxy_and_dedicated_group() {
        let raw = r#"
proxies:
  - name: "JP 01"
    type: ss
    server: 5.6.7.8
    port: 443
rules:
  - DOMAIN-SUFFIX,ignored.com,DIRECT
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Backup Nodes",
                mode: CompositionSourceMode::NodesOnly,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert_eq!(
            string_seq(group_by_name(&root, "PROXY"), "proxies"),
            vec!["Backup Nodes", "DIRECT"]
        );
        assert_eq!(
            string_seq(group_by_name(&root, "Backup Nodes"), "proxies"),
            vec!["JP 01"]
        );
        assert_eq!(string_seq(&root, "rules"), vec!["MATCH,PROXY"]);
    }

    #[test]
    fn full_plus_nodes_only_preserves_primary_names_and_attaches_node_pool() {
        let primary = r#"
dns:
  enable: true
proxies:
  - name: "HK 01"
    type: ss
    server: 1.1.1.1
    port: 443
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
rules:
  - GEOSITE,geolocation-!cn,节点选择
  - MATCH,节点选择
"#;
        let backup = r#"
proxies:
  - name: "HK 01"
    type: ss
    server: 2.2.2.2
    port: 443
  - name: "US 01"
    type: vmess
    server: 3.3.3.3
    port: 443
    dialer-proxy: "HK 01"
"#;
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "p-main",
                    label: "主力机场",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: primary,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "p-bak",
                    label: "备用机场",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: backup,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert!(root.contains_key(Value::from("dns")));
        // Primary group name & rules stay untouched (no renaming, no synthetic outer shell!).
        assert_eq!(
            string_seq(group_by_name(&root, "节点选择"), "proxies"),
            vec!["HK 01", "DIRECT", "备用机场"]
        );
        assert_eq!(
            string_seq(group_by_name(&root, "备用机场"), "proxies"),
            vec!["HK 01 @备用机场", "US 01"]
        );
        // dialer-proxy inside backup source is remapped to the disambiguated node name.
        let proxies = root
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
            .unwrap();
        let us01 = proxies
            .iter()
            .filter_map(Value::as_mapping)
            .find(|m| m.get(Value::from("name")).and_then(Value::as_str) == Some("US 01"))
            .unwrap();
        assert_eq!(
            us01.get(Value::from("dialer-proxy"))
                .and_then(Value::as_str),
            Some("HK 01 @备用机场")
        );
        assert_eq!(
            string_seq(&root, "rules"),
            vec!["GEOSITE,geolocation-!cn,节点选择", "MATCH,节点选择"]
        );
        assert!(!out.diagnostics.multi_full_warning);
        assert_eq!(out.diagnostics.renames.len(), 1);
    }

    #[test]
    fn full_plus_full_reserves_proxy_disambiguates_and_remaps_all_rule_forms() {
        let src_a = r#"
proxies:
  - name: "Shared"
    type: ss
    server: 1.1.1.1
    port: 443
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["Shared", "DIRECT"]
rule-providers:
  corp:
    type: http
    behavior: domain
    url: https://example.com/a.yaml
    path: ./rules/corp.yaml
    proxy: PROXY
rules:
  - RULE-SET,corp,PROXY,no-resolve
  - AND,((RULE-SET,corp),(NETWORK,TCP)),PROXY
  - MATCH,PROXY
"#;
        let src_b = r#"
proxies:
  - name: "Shared"
    type: ss
    server: 2.2.2.2
    port: 443
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["Shared", "DIRECT"]
rule-providers:
  corp:
    type: http
    behavior: domain
    url: https://example.com/b.yaml
    path: ./rules/corp.yaml
    proxy: PROXY
rules:
  - RULE-SET,corp,PROXY,no-resolve
  - AND,((RULE-SET,corp),(DST-PORT,443)),Shared
  - MATCH,DIRECT
"#;
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "SrcA",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: src_a,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "SrcB",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: src_b,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert!(out.diagnostics.multi_full_warning);

        // Synthetic PROXY reserved first -> both sources' PROXY groups disambiguated.
        assert_eq!(
            string_seq(group_by_name(&root, "PROXY"), "proxies"),
            vec!["PROXY @SrcA", "PROXY @SrcB", "DIRECT"]
        );

        // Rules remapped (including nested RULE-SET inside AND, target pointing to node, and whitelist MATCH,DIRECT fallback).
        let rules = string_seq(&root, "rules");
        assert_eq!(
            rules,
            vec![
                "RULE-SET,corp,PROXY @SrcA,no-resolve",
                "AND,((RULE-SET,corp),(NETWORK,TCP)),PROXY @SrcA",
                "RULE-SET,corp @SrcB,PROXY @SrcB,no-resolve",
                "AND,((RULE-SET,corp @SrcB),(DST-PORT,443)),Shared @SrcB",
                "MATCH,PROXY",
            ]
        );

        // Provider paths isolated and safe; rule-providers[*].proxy remapped.
        let rps = root
            .get(Value::from("rule-providers"))
            .and_then(Value::as_mapping)
            .unwrap();
        let corp_a = rps.get(Value::from("corp")).unwrap().as_mapping().unwrap();
        let corp_b = rps
            .get(Value::from("corp @SrcB"))
            .unwrap()
            .as_mapping()
            .unwrap();
        let path_a = corp_a.get(Value::from("path")).unwrap().as_str().unwrap();
        let path_b = corp_b.get(Value::from("path")).unwrap().as_str().unwrap();
        assert_ne!(path_a, path_b);
        assert!(is_safe_relative_provider_path(path_a));
        assert!(is_safe_relative_provider_path(path_b));
        assert_eq!(
            corp_a.get(Value::from("proxy")).and_then(Value::as_str),
            Some("PROXY @SrcA")
        );
        assert_eq!(
            corp_b.get(Value::from("proxy")).and_then(Value::as_str),
            Some("PROXY @SrcB")
        );
    }

    #[test]
    fn isolates_include_all_with_regex_filter_and_exclude_type() {
        let src_a = r#"
proxies:
  - name: "HK 01"
    type: ss
    server: 1.1.1.1
    port: 443
  - name: "HK 02"
    type: vmess
    server: 1.1.1.2
    port: 443
  - name: "US 01"
    type: ss
    server: 1.1.1.3
    port: 443
proxy-groups:
  - name: "Main"
    type: select
    proxies: ["HK Auto", "DIRECT"]
  - name: "HK Auto"
    type: url-test
    include-all-proxies: true
    filter: "HK"
    exclude-type: "vmess"
    url: https://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,Main
"#;
        let src_b = r#"
proxies:
  - name: "HK Extra"
    type: ss
    server: 2.2.2.2
    port: 443
"#;
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "A",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: src_a,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "B",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: src_b,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        let hk_auto = group_by_name(&root, "HK Auto");
        // Must contain ONLY SrcA's HK 01 (excludes US 01 via filter, HK 02 via exclude-type, HK Extra via source isolation).
        assert_eq!(string_seq(hk_auto, "proxies"), vec!["HK 01"]);
        assert!(!hk_auto.contains_key(Value::from("include-all-proxies")));
        assert!(!hk_auto.contains_key(Value::from("filter")));
    }

    #[test]
    fn rejects_sub_rules_explicitly_with_source_label() {
        let src_a = r#"
sub-rules:
  sub1:
    - MATCH,DIRECT
proxies: []
proxy-groups: []
rules:
  - SUB-RULE,(NETWORK,TCP),sub1
  - MATCH,DIRECT
"#;
        let src_b = "proxies: []\n";
        let err = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "CorpSub",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: src_a,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "Backup",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: src_b,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap_err();
        assert!(
            err.contains("CorpSub"),
            "expected source label in err: {err}"
        );
        assert!(
            err.contains("sub-rules"),
            "expected sub-rules in err: {err}"
        );
    }

    #[test]
    fn disambiguates_duplicate_names_within_source_and_remaps_provider_override() {
        let src_a = r#"
proxies:
  - name: "Relay"
    type: ss
    server: 1.1.1.1
    port: 443
proxy-groups:
  - name: "Main"
    type: select
    proxies: ["Relay", "DIRECT"]
rules:
  - MATCH,Main
"#;
        let src_b = r#"
proxies:
  - name: "Relay"
    type: ss
    server: 2.2.2.2
    port: 443
  - name: "Relay"
    type: ss
    server: 2.2.2.3
    port: 443
proxy-providers:
  pool:
    type: http
    url: https://example.com/pool.yaml
    proxy: "Relay"
    override:
      dialer-proxy: "Relay"
"#;
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "A",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: src_a,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "B",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: src_b,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert_eq!(
            string_seq(group_by_name(&root, "B"), "proxies"),
            vec!["Relay @B", "Relay @B #2"]
        );
        let pp = root
            .get(Value::from("proxy-providers"))
            .and_then(Value::as_mapping)
            .unwrap()
            .get(Value::from("pool"))
            .unwrap()
            .as_mapping()
            .unwrap();
        assert_eq!(
            pp.get(Value::from("proxy")).and_then(Value::as_str),
            Some("Relay @B")
        );
        assert_eq!(
            pp.get(Value::from("override"))
                .and_then(Value::as_mapping)
                .and_then(|o| o.get(Value::from("dialer-proxy")))
                .and_then(Value::as_str),
            Some("Relay @B")
        );
    }

    #[test]
    fn truncates_long_multibyte_utf8_provider_names_safely() {
        let long_cjk = "中国香港高速专线订阅节点池".repeat(8); // > 200 UTF-8 bytes
        assert!(long_cjk.len() > 200);
        let src_a = format!(
            "proxies: []\nproxy-providers:\n  \"{long_cjk}\":\n    type: http\n    url: https://a.example.com/p.yaml\nproxy-groups:\n  - name: Main\n    type: select\n    use: [\"{long_cjk}\"]\nrules:\n  - MATCH,Main\n"
        );
        let src_b = format!(
            "proxies: []\nproxy-providers:\n  \"{long_cjk}\":\n    type: http\n    url: https://b.example.com/p.yaml\n"
        );
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "超长中文源甲",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: &src_a,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "超长中文源乙",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: &src_b,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        let providers = root
            .get(Value::from("proxy-providers"))
            .and_then(Value::as_mapping)
            .unwrap();
        assert_eq!(providers.len(), 2);
        for (k, _) in providers {
            let name = k.as_str().unwrap();
            assert!(name.len() <= 200, "provider name too long: {}", name.len());
            assert!(is_safe_provider_name(name));
        }
    }

    #[test]
    fn preserves_filter_for_dynamic_providers_and_attaches_delegated_primary_selector() {
        let primary = r#"
proxies:
  - name: "HK 01"
    type: ss
    server: 1.1.1.1
    port: 443
  - name: "US 01"
    type: ss
    server: 1.1.1.2
    port: 443
proxy-providers:
  dyn:
    type: http
    url: https://a.example.com/dyn.yaml
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK Pool", "DIRECT"]
  - name: "漏网之鱼"
    type: select
    proxies: ["节点选择", "DIRECT"]
  - name: "HK Pool"
    type: url-test
    include-all: true
    filter: "HK"
    url: https://www.gstatic.com/generate_204
    interval: 300
rules:
  - GEOSITE,geolocation-!cn,节点选择
  - MATCH,漏网之鱼
"#;
        let backup = r#"
proxies:
  - name: "JP 01"
    type: ss
    server: 2.2.2.2
    port: 443
"#;
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "主机场",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: primary,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "备用",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: backup,
                    dialer_proxy: None,
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        // Dynamic provider `use` keeps `filter`, while static `proxies` are pre-filtered to HK 01 only.
        let hk_pool = group_by_name(&root, "HK Pool");
        assert_eq!(string_seq(hk_pool, "proxies"), vec!["HK 01"]);
        assert_eq!(string_seq(hk_pool, "use"), vec!["dyn"]);
        assert_eq!(
            hk_pool.get(Value::from("filter")).and_then(Value::as_str),
            Some("HK")
        );
        assert!(!hk_pool.contains_key(Value::from("include-all")));

        // The main egress group follows the MATCH selector, not its delegated child selector.
        assert_eq!(out.topology.main_group, "漏网之鱼");
        assert_eq!(
            out.topology.sources["pa"].exit_group.as_deref(),
            Some("漏网之鱼")
        );
        // Both MATCH group (漏网之鱼) and delegated rule-targeted selector (节点选择) receive 备用.
        assert!(
            string_seq(group_by_name(&root, "漏网之鱼"), "proxies").contains(&"备用".to_string())
        );
        assert!(
            string_seq(group_by_name(&root, "节点选择"), "proxies").contains(&"备用".to_string())
        );
    }

    #[test]
    fn injects_source_dialer_proxy_into_proxies_and_providers_without_cloning() {
        let transit = r#"
proxies:
  - { name: "Transit-1", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "Relay"
    type: select
    proxies: ["Transit-1"]
rules:
  - MATCH,Relay
"#;
        let landing = r#"
proxies:
  - { name: "Land-1", type: ss, server: 2.2.2.2, port: 443 }
  - { name: "Land-2", type: ss, server: 2.2.2.3, port: 443, dialer-proxy: "OldRelay" }
proxy-providers:
  land_sub:
    type: http
    url: https://example.com/land.yaml
    path: ./land.yaml
    override:
      dialer-proxy: "OldProviderRelay"
"#;
        let dialer = GroupTargetRef::ProfileGroup {
            profile_id: "pa".to_string(),
            group: "Relay".to_string(),
        };
        let out = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "Transit",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: transit,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "Landing",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: landing,
                    dialer_proxy: Some(&dialer),
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        let proxies = root
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
            .unwrap();
        assert_eq!(proxies.len(), 3, "must not clone nodes");
        for p in proxies {
            let map = p.as_mapping().unwrap();
            let name = map
                .get(Value::from("name"))
                .and_then(Value::as_str)
                .unwrap();
            if name.starts_with("Land-") {
                assert_eq!(
                    map.get(Value::from("dialer-proxy")).and_then(Value::as_str),
                    Some("Relay")
                );
            }
        }
        let provider_dialer = root
            .get(Value::from("proxy-providers"))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("land_sub")))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("override")))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("dialer-proxy")))
            .and_then(Value::as_str);
        assert_eq!(provider_dialer, Some("Relay"));
        assert!(out
            .topology
            .source_diagnostics
            .iter()
            .any(|d| d.code == diagnostics::SOURCE_DIALER_PROXY_OVERWRITTEN));
        assert_eq!(out.diagnostics.warnings.len(), 1);
    }

    #[test]
    fn missing_source_dialer_proxy_fails_closed() {
        let transit = r#"
proxies:
  - { name: "T1", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "Main"
    type: select
    proxies: ["T1"]
rules:
  - MATCH,Main
"#;
        let landing = r#"
proxies:
  - { name: "L1", type: ss, server: 2.2.2.2, port: 443 }
"#;
        let missing = GroupTargetRef::ProfileGroup {
            profile_id: "pa".to_string(),
            group: "Deleted".to_string(),
        };
        let err = compose_sources(
            &[
                SourceInput {
                    profile_id: "pa",
                    label: "Transit",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: transit,
                    dialer_proxy: None,
                },
                SourceInput {
                    profile_id: "pb",
                    label: "Landing",
                    mode: CompositionSourceMode::NodesOnly,
                    raw_yaml: landing,
                    dialer_proxy: Some(&missing),
                },
            ],
            &ComposeOptions::default(),
        )
        .unwrap_err();
        assert!(
            err.contains("pa") || err.contains("Deleted") || err.contains("不存在"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn info_node_filter_drops_matching_nodes_and_cleans_references() {
        let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "HK 02", type: ss, server: 2.2.2.2, port: 443, dialer-proxy: "剩余流量：100G" }
  - { name: "剩余流量：100G", type: ss, server: 3.3.3.3, port: 443 }
  - { name: "Test Node", type: ss, server: 4.4.4.4, port: 443 }
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["HK 01", "HK 02", "剩余流量：100G", "Test Node", "DIRECT"]
  - name: "Info Only"
    type: select
    proxies: ["剩余流量：100G"]
rules:
  - DOMAIN,example.com,剩余流量：100G
  - MATCH,PROXY
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default()
                .with_info_node_filter(InfoNodeFilter::new(true, &["test node".to_string()])),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert_eq!(out.topology.static_nodes, vec!["HK 01", "HK 02"]);
        assert_eq!(out.diagnostics.proxy_count, 2);
        assert_eq!(
            string_seq(group_by_name(&root, "PROXY"), "proxies"),
            vec!["HK 01", "HK 02", "DIRECT"]
        );
        assert_eq!(
            string_seq(group_by_name(&root, "Info Only"), "proxies"),
            vec!["DIRECT"]
        );
        assert_eq!(string_seq(&root, "rules"), vec!["MATCH,PROXY"]);
        let hk02 = root
            .get(Value::from("proxies"))
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Value::as_mapping)
            .find(|m| m.get(Value::from("name")).and_then(Value::as_str) == Some("HK 02"))
            .unwrap();
        assert!(!hk02.contains_key(Value::from("dialer-proxy")));
    }

    #[test]
    fn info_node_filter_merges_provider_exclude_filter_and_respects_toggle() {
        let raw = r#"
proxies: []
proxy-providers:
  main:
    type: http
    url: https://example.com/sub.yaml
    path: providers/main.yaml
    exclude-filter: "维护"
proxy-groups:
  - name: "PROXY"
    type: select
    use: ["main"]
rules:
  - MATCH,PROXY
"#;
        let enabled = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default()
                .with_info_node_filter(InfoNodeFilter::new(true, &["倍率".to_string()])),
        )
        .unwrap();
        let root = parse_yaml(&enabled.yaml);
        let provider = root
            .get(Value::from("proxy-providers"))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("main")))
            .and_then(Value::as_mapping)
            .unwrap();
        let exclude = provider
            .get(Value::from("exclude-filter"))
            .and_then(Value::as_str)
            .unwrap();
        assert!(exclude.contains(INFO_NODE_EXCLUDE_FILTER));
        assert!(exclude.contains("倍率"));
        assert!(exclude.contains("维护"));

        let disabled = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default(),
        )
        .unwrap();
        assert_eq!(disabled.yaml, raw);
    }

    #[test]
    fn info_node_filter_cleans_non_proxy_references_and_sub_rules() {
        let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 3.3.3.3, port: 443 }
proxy-providers:
  sub1:
    type: http
    url: https://example.com/sub.yaml
    path: providers/sub1.yaml
    proxy: "剩余流量：100G"
    override:
      dialer-proxy: "剩余流量：100G"
rule-providers:
  rules1:
    type: http
    behavior: classical
    url: https://example.com/rules.yaml
    path: providers/rules1.yaml
    proxy: "剩余流量：100G"
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["HK 01", "剩余流量：100G"]
    dialer-proxy: "剩余流量：100G"
sub-rules:
  sub1:
    - DOMAIN,example.com,剩余流量：100G
    - MATCH,剩余流量：100G
rules:
  - DOMAIN,example.org,剩余流量：100G
  - MATCH,PROXY
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default().with_info_node_filter(InfoNodeFilter::new(true, &[])),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        let group = group_by_name(&root, "PROXY");
        assert!(!group.contains_key(Value::from("dialer-proxy")));
        let provider = root
            .get(Value::from("proxy-providers"))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("sub1")))
            .and_then(Value::as_mapping)
            .unwrap();
        assert!(!provider.contains_key(Value::from("proxy")));
        assert!(!provider
            .get(Value::from("override"))
            .and_then(Value::as_mapping)
            .is_some_and(|o| o.contains_key(Value::from("dialer-proxy"))));
        let rule_provider = root
            .get(Value::from("rule-providers"))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("rules1")))
            .and_then(Value::as_mapping)
            .unwrap();
        assert!(!rule_provider.contains_key(Value::from("proxy")));
        let sub_rules = root
            .get(Value::from("sub-rules"))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("sub1")))
            .and_then(Value::as_sequence)
            .unwrap();
        let sub_lines: Vec<String> = sub_rules
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(sub_lines, vec!["MATCH,PROXY"]);
        assert_eq!(string_seq(&root, "rules"), vec!["MATCH,PROXY"]);
    }

    #[test]
    fn info_node_filter_treats_false_or_empty_group_sources_as_empty() {
        let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 3.3.3.3, port: 443 }
proxy-groups:
  - name: "FalseInclude"
    type: select
    proxies: ["剩余流量：100G"]
    include-all: false
  - name: "EmptyUse"
    type: select
    proxies: ["剩余流量：100G"]
    use: []
  - name: "TrueInclude"
    type: select
    proxies: ["剩余流量：100G"]
    include-all: true
rules:
  - MATCH,PROXY
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default().with_info_node_filter(InfoNodeFilter::new(true, &[])),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert_eq!(
            string_seq(group_by_name(&root, "FalseInclude"), "proxies"),
            vec!["DIRECT"]
        );
        assert_eq!(
            string_seq(group_by_name(&root, "EmptyUse"), "proxies"),
            vec!["DIRECT"]
        );
        let true_include = group_by_name(&root, "TrueInclude");
        assert!(!true_include.contains_key(Value::from("proxies")));
        assert_eq!(
            true_include
                .get(Value::from("include-all"))
                .and_then(Value::as_bool),
            Some(true)
        );
    }

    #[test]
    fn info_node_filter_respects_toggle_for_multi_source_selector_group() {
        let primary = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
rules:
  - MATCH,节点选择
"#;
        let backup = r#"
proxies:
  - { name: "JP 01", type: ss, server: 2.2.2.2, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 3.3.3.3, port: 443 }
"#;
        let inputs = [
            SourceInput {
                profile_id: "p-main",
                label: "主力",
                mode: CompositionSourceMode::Full,
                raw_yaml: primary,
                dialer_proxy: None,
            },
            SourceInput {
                profile_id: "p-backup",
                label: "备用",
                mode: CompositionSourceMode::NodesOnly,
                raw_yaml: backup,
                dialer_proxy: None,
            },
        ];
        let enabled = compose_sources(
            &inputs,
            &ComposeOptions::default().with_info_node_filter(InfoNodeFilter::new(true, &[])),
        )
        .unwrap();
        let enabled_root = parse_yaml(&enabled.yaml);
        assert_eq!(
            string_seq(group_by_name(&enabled_root, "备用"), "proxies"),
            vec!["JP 01"]
        );

        let disabled = compose_sources(&inputs, &ComposeOptions::default()).unwrap();
        let disabled_root = parse_yaml(&disabled.yaml);
        assert_eq!(
            string_seq(group_by_name(&disabled_root, "备用"), "proxies"),
            vec!["JP 01", "剩余流量：100G"]
        );
    }

    #[test]
    fn info_node_filter_terminal_match_falls_back_to_main_group() {
        let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 3.3.3.3, port: 443 }
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["HK 01", "剩余流量：100G"]
rules:
  - MATCH,剩余流量：100G
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default().with_info_node_filter(InfoNodeFilter::new(true, &[])),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        assert_eq!(string_seq(&root, "rules"), vec!["MATCH,PROXY"]);
    }

    #[test]
    fn info_node_filter_escapes_provider_keyword_regex() {
        let raw = r#"
proxies: []
proxy-providers:
  main:
    type: http
    url: https://example.com/sub.yaml
    path: providers/main.yaml
proxy-groups:
  - name: "PROXY"
    type: select
    use: ["main"]
rules:
  - MATCH,PROXY
"#;
        let out = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "Airport",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default()
                .with_info_node_filter(InfoNodeFilter::new(true, &["A.B+[x]".to_string()])),
        )
        .unwrap();
        let root = parse_yaml(&out.yaml);
        let exclude = root
            .get(Value::from("proxy-providers"))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("main")))
            .and_then(Value::as_mapping)
            .and_then(|m| m.get(Value::from("exclude-filter")))
            .and_then(Value::as_str)
            .unwrap();
        assert!(exclude.contains(r"a\.b\+\[x\]"));
        let re = Regex::new(exclude).unwrap();
        assert!(re.is_match("A.B+[x] node"));
        assert!(!re.is_match("A-B-x node"));
    }
}
