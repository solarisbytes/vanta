use crate::core::composer::ComposeOutput;
use crate::core::models::{
    effective_delay_test_url, is_supported_core_log_level, is_supported_find_process_mode,
    is_supported_tun_stack, normalize_and_validate_bypass_entry, AppSettings, BypassEntry,
    OverrideFileV2, PlacementPosition, PlannedRule, RuleSource, DEFAULT_CORE_LOG_LEVEL,
    DEFAULT_FIND_PROCESS_MODE, DEFAULT_TUN_STACK,
};
use crate::core::paths::AppPaths;
use crate::core::policy::{self, CompiledPlacement, CompiledPolicyGroup, CompiledPolicyPlan};
use crate::core::runtime_dns::{resolve_tun_dns_policy, TUN_DNS_POLICY_PROFILE};
use crate::core::sources::{self, compile::RemoteCompileOutput, SourcesFile};
use crate::t;
use serde_yaml_ng::{Mapping, Value};
use std::collections::{HashMap, HashSet};

/// Re-exported from `core::policy::filter` so existing callers keep working.
#[allow(unused_imports)]
pub use crate::core::policy::filter::INFO_NODE_EXCLUDE_FILTER;

pub const DEFAULT_BASE_YAML: &str = r#"mixed-port: 7897
allow-lan: false
mode: rule
log-level: warning
proxies: []
proxy-groups:
  - name: "PROXY"
    type: select
    proxies:
      - DIRECT
rules:
  - MATCH,DIRECT
"#;

/// Rules injected ahead of user/profile rules when automatic leak protection is enabled.
///
/// They close encrypted-DNS and QUIC bypasses while leaving normal TCP traffic usable.
/// WebRTC media is deliberately not blocked here: TUN carries its UDP through the proxy
/// in the default mode; browser-side strict WebRTC controls remain a manual option.
pub const LEAK_GUARD_RULES: &[&str] = &[
    // DoT / DoQ bypass the hijacked port-53 resolver.
    "DST-PORT,853,REJECT",
    // HTTP/3 and DoQ over UDP 443 bypass TCP-oriented proxy rules; fall back to TCP.
    "AND,((NETWORK,UDP),(DST-PORT,443)),REJECT",
    // Known public DoH endpoints. IP-literal or ECH-enabled endpoints still need
    // browser-side policy, so these rules are defense in depth rather than a guarantee.
    "DOMAIN-SUFFIX,dns.google,REJECT",
    "DOMAIN-SUFFIX,cloudflare-dns.com,REJECT",
    "DOMAIN-SUFFIX,dns.quad9.net,REJECT",
    "DOMAIN-SUFFIX,doh.opendns.com,REJECT",
    "DOMAIN-SUFFIX,dns.nextdns.io,REJECT",
    "DOMAIN-SUFFIX,doh.pub,REJECT",
    "DOMAIN-SUFFIX,dns.alidns.com,REJECT",
    "DOMAIN-SUFFIX,doh.dns.apple.com,REJECT",
    "DOMAIN-SUFFIX,dns.adguard-dns.com,REJECT",
];

/// Extra network rules for strict leak protection. These block the most common
/// WebRTC STUN/TURN ports and may break web meetings; they do not replace
/// browser-side WebRTC controls (TURN can still use 443 and browsers control
/// whether non-proxied UDP is allowed).
pub const LEAK_GUARD_STRICT_RULES: &[&str] = &[
    "DST-PORT,3478,REJECT",
    "DST-PORT,5349,REJECT",
    "AND,((NETWORK,UDP),(DST-PORT,19302-19309)),REJECT",
];

/// AliDNS / DNSPod DoH, addressed by IP so no bootstrap lookup is needed.
const LOCAL_DOH_NAMESERVERS: [&str; 2] = [
    "https://223.5.5.5/dns-query",
    "https://1.12.12.12/dns-query",
];

/// Split-DNS upstreams must stay DIRECT even under `respect-rules`, regardless of
/// whether the profile has a `GEOIP,CN,DIRECT` rule ahead of its `MATCH` rule.
const LOCAL_DOH_DIRECT_RULES: [&str; 2] = [
    "IP-CIDR,223.5.5.5/32,DIRECT,no-resolve",
    "IP-CIDR,1.12.12.12/32,DIRECT,no-resolve",
];

/// Browser origins allowed to call Mihomo's loopback controller directly.
///
/// The webview no longer talks to the controller (all controller access goes
/// through Rust IPC), so shipped builds intentionally allow only a placeholder
/// origin that never matches. The list must stay non-empty: Mihomo treats an
/// empty `allow-origins` as `*`. Debug builds keep the Vite dev origins.
#[cfg(debug_assertions)]
const CONTROLLER_ALLOWED_ORIGINS: &[&str] = &["http://localhost:1420", "http://127.0.0.1:1420"];
#[cfg(not(debug_assertions))]
const CONTROLLER_ALLOWED_ORIGINS: &[&str] = &["http://vanta.invalid"];

fn controller_allowed_origins() -> Vec<Value> {
    CONTROLLER_ALLOWED_ORIGINS
        .iter()
        .map(|origin| Value::from(*origin))
        .collect()
}

fn split_leak_guard_rules() -> (Vec<&'static str>, Vec<&'static str>) {
    LEAK_GUARD_RULES
        .iter()
        .copied()
        .partition(|rule| rule.starts_with("DOMAIN-SUFFIX,"))
}

/// Rule lines that `merge_config_yaml` injects ahead of custom and profile rules.
///
/// - Split-DNS DoH upstreams get explicit DIRECT routes whenever TUN hardening
///   replaces the profile DNS policy, so `respect-rules` cannot proxy them.
/// - Public DoH domain blocks stay ahead of coexistence bypass entries.
/// - Coexistence bypass entries sit ahead of port-based QUIC/STUN guard rules
///   so explicitly bypassed internal/Tailscale domains are not disrupted.
fn injected_rule_lines(settings: &AppSettings) -> Vec<String> {
    let mut lines = Vec::new();
    let mut port_guard_lines = Vec::new();
    if settings.tun_enabled {
        if resolve_tun_dns_policy(settings).policy != TUN_DNS_POLICY_PROFILE {
            lines.extend(LOCAL_DOH_DIRECT_RULES.iter().map(|s| (*s).to_string()));
        }
        if settings.leak_protection_enabled {
            let (domain_guards, port_guards) = split_leak_guard_rules();
            lines.extend(domain_guards.into_iter().map(str::to_string));
            port_guard_lines.extend(port_guards.into_iter().map(str::to_string));
            if settings.leak_protection_strict {
                port_guard_lines.extend(LEAK_GUARD_STRICT_RULES.iter().map(|s| (*s).to_string()));
            }
        }
    }
    for entry in &settings.bypass_entries {
        let Ok(normalized) = normalize_and_validate_bypass_entry(entry) else {
            continue;
        };
        match normalized {
            BypassEntry::Cidr(cidr) => {
                let rule_type = if cidr.contains(':') {
                    "IP-CIDR6"
                } else {
                    "IP-CIDR"
                };
                lines.push(format!("{rule_type},{cidr},DIRECT,no-resolve"));
            }
            BypassEntry::DomainSuffix(suffix) => {
                lines.push(format!("DOMAIN-SUFFIX,{suffix},DIRECT"));
            }
        }
    }
    lines.extend(port_guard_lines);
    lines
}

fn apply_builtin_safe_defaults(root_map: &mut Mapping) {
    if !root_map.contains_key(Value::from("tcp-concurrent")) {
        set_key(root_map, "tcp-concurrent", Value::from(true));
    }
    if !root_map.contains_key(Value::from("unified-delay")) {
        set_key(root_map, "unified-delay", Value::from(true));
    }
    let mut profile = root_map
        .get(Value::from("profile"))
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    if !profile.contains_key(Value::from("store-selected")) {
        profile.insert(Value::from("store-selected"), Value::from(true));
    }
    if !profile.contains_key(Value::from("store-fake-ip")) {
        profile.insert(Value::from("store-fake-ip"), Value::from(true));
    }
    set_key(root_map, "profile", Value::Mapping(profile));
}

fn merge_bypass_fake_ip_filter(root_map: &mut Mapping, settings: &AppSettings) {
    let mut additions = Vec::new();
    for entry in &settings.bypass_entries {
        if let Ok(BypassEntry::DomainSuffix(suffix)) = normalize_and_validate_bypass_entry(entry) {
            additions.push(format!("+.{suffix}"));
        }
    }
    if additions.is_empty() {
        return;
    }
    if !settings.tun_enabled
        && !root_map
            .get(Value::from("dns"))
            .is_some_and(Value::is_mapping)
    {
        return;
    }
    let mut dns = root_map
        .get(Value::from("dns"))
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    let mut filters = dns
        .get(Value::from("fake-ip-filter"))
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default();
    let mut seen: HashSet<String> = filters
        .iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    for item in additions {
        if seen.insert(item.to_ascii_lowercase()) {
            filters.push(Value::from(item));
        }
    }
    dns.insert(Value::from("fake-ip-filter"), Value::Sequence(filters));
    set_key(root_map, "dns", Value::Mapping(dns));
}

pub fn merge_config_yaml(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
) -> Result<String, String> {
    let compiled = policy::compile_validated_with_info_node_filter(
        composed.map(|output| &output.topology),
        overrides,
        settings.filter_info_nodes,
    )?;
    merge_config_yaml_with_plan(composed, settings, &compiled)
}

pub fn merge_config_yaml_with_sources(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    paths: &AppPaths,
) -> Result<String, String> {
    let compiled = policy::compile_validated_with_info_node_filter(
        composed.map(|output| &output.topology),
        overrides,
        settings.filter_info_nodes,
    )?;
    merge_config_yaml_with_plan_and_sources(
        composed, settings, &compiled, overrides, sources, paths,
    )
}

pub fn merge_config_yaml_with_plan_and_sources(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    compiled: &CompiledPolicyPlan,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    paths: &AppPaths,
) -> Result<String, String> {
    let remote = compile_remote_for_composed(
        composed,
        compiled,
        overrides,
        sources,
        paths,
        settings.filter_info_nodes,
    );
    merge_config_yaml_with_plan_and_remote(composed, settings, compiled, Some(&remote))
}

pub fn compile_remote_for_composed(
    composed: Option<&ComposeOutput>,
    compiled: &CompiledPolicyPlan,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    paths: &AppPaths,
    exclude_info_nodes: bool,
) -> RemoteCompileOutput {
    let source_yaml = composed
        .map(|output| output.yaml.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_BASE_YAML);
    let existing_provider_names: HashSet<String> = serde_yaml_ng::from_str::<Value>(source_yaml)
        .ok()
        .and_then(|root| {
            root.get(Value::from("rule-providers"))
                .and_then(Value::as_mapping)
                .map(|map| {
                    map.keys()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
        })
        .unwrap_or_default();
    let local_rule_lines: Vec<String> = compiled
        .compiled_rules
        .iter()
        .map(|rule| rule.line.clone())
        .collect();
    sources::compile::compile_remote_sources(
        paths,
        sources,
        composed.map(|output| &output.topology),
        &overrides.policies,
        &local_rule_lines,
        &existing_provider_names,
        exclude_info_nodes,
    )
}

pub fn merge_config_yaml_with_plan(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    compiled: &CompiledPolicyPlan,
) -> Result<String, String> {
    merge_config_yaml_with_plan_and_remote(composed, settings, compiled, None)
}

fn rule_line_is_terminal(line: &str) -> bool {
    let rule_type = line
        .trim()
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    rule_type == "MATCH" || rule_type == "FINAL"
}

fn merge_config_yaml_with_plan_and_remote(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    compiled: &CompiledPolicyPlan,
    remote: Option<&RemoteCompileOutput>,
) -> Result<String, String> {
    let source = composed
        .map(|output| output.yaml.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_BASE_YAML);

    let mut root: Value = serde_yaml_ng::from_str(source)
        .map_err(|e| t!("config.engine.parseProfileYamlFailed", e = e))?;

    let root_map = root
        .as_mapping_mut()
        .ok_or_else(|| t!("config.engine.profileYamlRootNotMapping"))?;

    // 1. Inject runtime settings & safe built-in defaults
    apply_builtin_safe_defaults(root_map);
    set_key(root_map, "mixed-port", Value::from(settings.mixed_port));
    set_key(root_map, "allow-lan", Value::from(settings.allow_lan));
    set_key(root_map, "ipv6", Value::from(settings.ipv6));
    set_key(root_map, "mode", Value::from(settings.mode.as_str()));
    // `AppSettings::sanitized` fixes values loaded from disk, but configs built
    // directly (tests, imports) must not be able to emit an invalid level.
    let log_level = if is_supported_core_log_level(&settings.core_log_level) {
        settings.core_log_level.as_str()
    } else {
        DEFAULT_CORE_LOG_LEVEL
    };
    set_key(root_map, "log-level", Value::from(log_level));
    // The app setting is authoritative and overrides any profile value so the
    // UI control always reflects the running behavior.
    let find_process_mode = if is_supported_find_process_mode(&settings.find_process_mode) {
        settings.find_process_mode.as_str()
    } else {
        DEFAULT_FIND_PROCESS_MODE
    };
    set_key(
        root_map,
        "find-process-mode",
        Value::from(find_process_mode),
    );
    set_key(
        root_map,
        "external-controller",
        Value::from(format!("127.0.0.1:{}", settings.controller_port)),
    );
    if settings.controller_secret.trim().is_empty() {
        return Err(t!("config.engine.controllerSecretEmpty"));
    }
    set_key(
        root_map,
        "secret",
        Value::from(settings.controller_secret.as_str()),
    );

    // Keep CORS restricted so arbitrary web pages cannot read the local controller API.
    // Shipped builds use a placeholder origin that never matches (all controller access
    // goes through Rust IPC); debug builds keep the Vite dev origins.
    let mut cors = Mapping::new();
    cors.insert(
        Value::from("allow-origins"),
        Value::Sequence(controller_allowed_origins()),
    );
    cors.insert(Value::from("allow-private-network"), Value::from(false));
    set_key(root_map, "external-controller-cors", Value::Mapping(cors));

    if settings.tun_enabled {
        let tun_stack = if is_supported_tun_stack(&settings.tun_stack) {
            settings.tun_stack.as_str()
        } else {
            DEFAULT_TUN_STACK
        };
        let mut tun = Mapping::new();
        tun.insert(Value::from("enable"), Value::from(true));
        tun.insert(Value::from("stack"), Value::from(tun_stack));
        tun.insert(Value::from("auto-route"), Value::from(true));
        tun.insert(Value::from("auto-detect-interface"), Value::from(true));
        tun.insert(
            Value::from("strict-route"),
            Value::from(settings.tun_strict_route),
        );
        let exclude_cidrs: Vec<Value> = settings
            .bypass_entries
            .iter()
            .filter_map(|entry| match normalize_and_validate_bypass_entry(entry) {
                Ok(BypassEntry::Cidr(cidr)) => Some(Value::from(cidr)),
                _ => None,
            })
            .collect();
        if !exclude_cidrs.is_empty() {
            tun.insert(
                Value::from("route-exclude-address"),
                Value::Sequence(exclude_cidrs),
            );
        }
        // macOS/Linux default `dns-mode` is disabled, leaving the OS on the LAN/router DNS
        // (which TUN cannot hijack). Make Mihomo take over system DNS and intercept port 53.
        tun.insert(Value::from("dns-mode"), Value::from("hijack"));
        tun.insert(
            Value::from("dns-hijack"),
            Value::Sequence(vec![Value::from("any:53"), Value::from("tcp://any:53")]),
        );
        set_key(root_map, "tun", Value::Mapping(tun));

        // TUN mode must not rely on profile/domestic DNS: fake-ip answers local resolver
        // queries, while Mihomo's own upstream lookups also follow proxy rules to avoid leaks.
        harden_tun_dns(root_map, settings);
        merge_bypass_fake_ip_filter(root_map, settings);

        // Enable domain sniffer so TUN mode overrides poisoned LAN-router DNS IPs via TLS/HTTP/QUIC SNI
        if !root_map.contains_key(Value::from("sniffer")) {
            let mut http_sniff = Mapping::new();
            http_sniff.insert(
                Value::from("ports"),
                Value::Sequence(vec![Value::from(80), Value::from("8080-8880")]),
            );
            http_sniff.insert(Value::from("override-destination"), Value::from(true));

            let mut tls_sniff = Mapping::new();
            tls_sniff.insert(
                Value::from("ports"),
                Value::Sequence(vec![Value::from(443), Value::from(8443)]),
            );

            let mut quic_sniff = Mapping::new();
            quic_sniff.insert(
                Value::from("ports"),
                Value::Sequence(vec![Value::from(443), Value::from(8443)]),
            );

            let mut sniff = Mapping::new();
            sniff.insert(Value::from("HTTP"), Value::Mapping(http_sniff));
            sniff.insert(Value::from("TLS"), Value::Mapping(tls_sniff));
            sniff.insert(Value::from("QUIC"), Value::Mapping(quic_sniff));

            let mut sniffer = Mapping::new();
            sniffer.insert(Value::from("enable"), Value::from(true));
            sniffer.insert(Value::from("force-dns-mapping"), Value::from(true));
            sniffer.insert(Value::from("parse-pure-ip"), Value::from(true));
            sniffer.insert(Value::from("override-destination"), Value::from(true));
            sniffer.insert(Value::from("sniff"), Value::Mapping(sniff));
            set_key(root_map, "sniffer", Value::Mapping(sniffer));
        }
    } else {
        let mut tun = Mapping::new();
        tun.insert(Value::from("enable"), Value::from(false));
        set_key(root_map, "tun", Value::Mapping(tun));
        merge_bypass_fake_ip_filter(root_map, settings);
    }

    // 2. Prepend compiled policy groups (deduplicating by group name)
    let custom_group_names: HashSet<String> = compiled
        .groups
        .iter()
        .map(|group| group.name.clone())
        .collect();

    if !compiled.groups.is_empty() {
        let existing_groups = match root_map.get(Value::from("proxy-groups")) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Sequence(items)) => items.clone(),
            Some(_) => return Err(t!("config.engine.proxyGroupsNotList")),
        };

        let default_probe_url = effective_delay_test_url(settings);
        let mut merged_groups: Vec<Value> = compiled
            .groups
            .iter()
            .map(|group| build_group_yaml_value(group, default_probe_url))
            .collect();

        for group_val in existing_groups {
            let name = group_val
                .as_mapping()
                .and_then(|mapping| mapping.get(Value::from("name")))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            if !custom_group_names.contains(name) {
                merged_groups.push(group_val);
            }
        }

        apply_compiled_placements(&mut merged_groups, &compiled.placements)?;
        set_key(root_map, "proxy-groups", Value::Sequence(merged_groups));
    }
    // Profile probe groups default to a 300 s interval, which wakes every
    // member node's HTTP check 12 times an hour. Clamp the runtime copy to a
    // calmer floor; user-defined custom groups keep their explicit interval.
    normalize_probe_group_intervals(root_map, &custom_group_names);

    // 3. Take over profile rule targets claimed by custom groups or single-rule bindings,
    //    then prepend compiled custom rules ahead of the rewritten profile rules.
    if !compiled.target_rewrites.is_empty() || !compiled.rule_rewrites.is_empty() {
        if let Some(rules) = root_map
            .get(Value::from("rules"))
            .and_then(Value::as_sequence)
            .cloned()
        {
            let mut changed = false;
            // Rewrite in place so non-string entries keep their position and are never dropped.
            let next: Vec<Value> = rules
                .iter()
                .map(|value| match value.as_str() {
                    Some(line) => {
                        let (rewritten, original) = policy::rewrite_profile_rule_line(
                            line,
                            &compiled.target_rewrites,
                            &compiled.rule_rewrites,
                        );
                        if original.is_some() {
                            changed = true;
                        }
                        Value::from(rewritten.as_str())
                    }
                    None => value.clone(),
                })
                .collect();
            if changed {
                set_key(root_map, "rules", Value::Sequence(next));
            }
        }
    }

    if let Some(remote) = remote {
        if !remote.providers.is_empty() {
            let mut provider_map = root_map
                .get(Value::from("rule-providers"))
                .and_then(Value::as_mapping)
                .cloned()
                .unwrap_or_default();
            for (name, value) in &remote.providers {
                if provider_map.contains_key(Value::from(name.as_str())) {
                    return Err(sources::diagnostics::message_for(
                        sources::diagnostics::REMOTE_PROVIDER_NAME_COLLISION,
                        &std::collections::BTreeMap::from([("name".to_string(), name.clone())]),
                    ));
                }
                provider_map.insert(Value::from(name.as_str()), value.clone());
            }
            set_key(root_map, "rule-providers", Value::Mapping(provider_map));
        }
    }

    let mut non_terminal_rules: Vec<Value> = Vec::new();
    let mut terminal_rules: Vec<Value> = Vec::new();
    for rule in &compiled.compiled_rules {
        if rule_line_is_terminal(&rule.line) {
            terminal_rules.push(Value::from(rule.line.as_str()));
        } else {
            non_terminal_rules.push(Value::from(rule.line.as_str()));
        }
    }
    let remote_rules: Vec<Value> = remote
        .map(|output| {
            output
                .rules
                .iter()
                .map(|line| Value::from(line.as_str()))
                .collect()
        })
        .unwrap_or_default();
    // Injected guard rules take precedence over both custom and profile rules.
    let guard_rules: Vec<Value> = injected_rule_lines(settings)
        .into_iter()
        .map(Value::from)
        .collect();

    if !guard_rules.is_empty()
        || !non_terminal_rules.is_empty()
        || !remote_rules.is_empty()
        || !terminal_rules.is_empty()
    {
        let existing_rules = root_map
            .get(Value::from("rules"))
            .and_then(|v| v.as_sequence())
            .cloned()
            .unwrap_or_default();

        let mut merged_rules = guard_rules;
        merged_rules.extend(non_terminal_rules);
        merged_rules.extend(remote_rules);
        merged_rules.extend(terminal_rules);
        merged_rules.extend(existing_rules);
        set_key(root_map, "rules", Value::Sequence(merged_rules));
    }

    sanitize_runtime_map_with_options(root_map, settings.tun_enabled, false)?;
    serde_yaml_ng::to_string(&root)
        .map_err(|e| t!("config.composer.synthesizeRuntimeFailed", e = e))
}

/// Top-level Mihomo keys that must never come from a profile.
///
/// The privileged service runs Mihomo as root, so profile-controlled keys that can
/// bind privileged ports, program packet filters, select interfaces, write/download
/// files or expose extra controllers are stripped before the runtime config is written.
const FORBIDDEN_RUNTIME_KEYS: &[&str] = &[
    "port",
    "socks-port",
    "redir-port",
    "tproxy-port",
    "listeners",
    "tunnels",
    "bind-address",
    "iptables",
    "ebpf",
    "routing-mark",
    "interface-name",
    "external-controller-unix",
    "external-controller-pipe",
    "external-controller-tls",
    "external-ui",
    "external-ui-url",
    "external-ui-name",
    "geox-url",
    "geo-auto-update",
    // Geo routing is standardized on the app-managed geoip.metadb; never let a
    // profile switch Mihomo to an unmanaged geoip.dat download path.
    "geodata-mode",
    "mmdb",
    "asn",
];

fn sanitize_runtime_map_with_options(
    root_map: &mut Mapping,
    require_https_providers: bool,
    restrict_file_providers: bool,
) -> Result<(), String> {
    for key in FORBIDDEN_RUNTIME_KEYS {
        root_map.remove(Value::from(*key));
    }
    // A profile-supplied DNS listener could bind a privileged/all-interface port
    // (as root in service mode). Mihomo's default `dns.listen` is empty, so removing
    // the key leaves no extra listener; TUN mode uses `dns-mode: hijack` instead.
    if let Some(dns) = root_map.get_mut(Value::from("dns")) {
        if let Some(dns_map) = dns.as_mapping_mut() {
            dns_map.remove(Value::from("listen"));
        }
    }
    sanitize_provider_map(
        root_map,
        "proxy-providers",
        require_https_providers,
        restrict_file_providers,
    )?;
    sanitize_provider_map(
        root_map,
        "rule-providers",
        require_https_providers,
        restrict_file_providers,
    )?;
    Ok(())
}

fn sanitize_provider_map(
    root_map: &mut Mapping,
    key: &str,
    require_https: bool,
    restrict_file_providers: bool,
) -> Result<(), String> {
    let Some(value) = root_map.get_mut(Value::from(key)) else {
        return Ok(());
    };
    let Some(providers) = value.as_mapping_mut() else {
        return Err(t!("config.engine.configKeyNotObject", key = key));
    };
    for (name_value, provider) in providers.iter_mut() {
        let name = name_value
            .as_str()
            .ok_or_else(|| t!("config.engine.nameNotString", key = key))?;
        if !is_safe_provider_name(name) {
            return Err(t!("config.engine.unsafeName", key = key, name = name));
        }
        let Some(provider_map) = provider.as_mapping_mut() else {
            continue;
        };
        if let Some(url_value) = provider_map.get(Value::from("url")) {
            let url = url_value.as_str().unwrap_or("");
            let lower = url.to_ascii_lowercase();
            let allowed = if require_https {
                lower.starts_with("https://")
            } else {
                lower.starts_with("http://") || lower.starts_with("https://")
            };
            if !allowed {
                let schemes = if require_https { "https" } else { "http/https" };
                return Err(t!(
                    "config.engine.urlSchemeUnsupported",
                    key = key,
                    schemes = schemes
                ));
            }
        }
        let explicit_type = provider_map
            .get(Value::from("type"))
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_ascii_lowercase);
        let has_url = provider_map.get(Value::from("url")).is_some();
        let provider_type = explicit_type.unwrap_or_else(|| {
            if has_url {
                "http".to_string()
            } else {
                "file".to_string()
            }
        });
        if restrict_file_providers {
            if provider_type == "file" {
                let path = provider_map
                    .get(Value::from("path"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if key != "rule-providers" || !is_remote_snapshot_provider_path(path) {
                    return Err(t!("config.engine.unsafePath", key = key, path = path));
                }
            } else {
                if !has_url {
                    return Err(t!(
                        "config.engine.urlSchemeUnsupported",
                        key = key,
                        schemes = "https"
                    ));
                }
                let ext = if key == "rule-providers"
                    && provider_map
                        .get(Value::from("format"))
                        .and_then(Value::as_str)
                        == Some("mrs")
                {
                    "mrs"
                } else {
                    "yaml"
                };
                let digest = crate::core::sources::sha256_hex(name.as_bytes());
                let safe_path = format!("providers/http/{}.{ext}", &digest[..32]);
                set_key(provider_map, "path", Value::from(safe_path));
            }
        } else if let Some(path_value) = provider_map.get(Value::from("path")) {
            let path = path_value
                .as_str()
                .ok_or_else(|| t!("config.engine.pathNotString", key = key))?;
            if !is_safe_relative_provider_path(path) {
                return Err(t!("config.engine.unsafePath", key = key, path = path));
            }
        }
    }
    Ok(())
}

pub fn is_remote_snapshot_provider_path(path: &str) -> bool {
    let mut segments = path.split('/');
    let Some(root) = segments.next() else {
        return false;
    };
    let Some(source_id) = segments.next() else {
        return false;
    };
    let Some(set_id) = segments.next() else {
        return false;
    };
    let Some(file) = segments.next() else {
        return false;
    };
    if segments.next().is_some()
        || root != "sources"
        || !crate::core::sources::is_valid_source_id(source_id)
        || !crate::core::sources::is_valid_identifier(set_id)
    {
        return false;
    }
    let Some((sha, ext)) = file.split_once('.') else {
        return false;
    };
    crate::core::sources::is_valid_sha256_hex(sha) && matches!(ext, "yaml" | "txt" | "mrs")
}

pub fn is_safe_provider_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 200
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.chars().any(|c| c.is_control())
}

/// Provider files are written under Mihomo's home dir (`-d`), so only relative,
/// traversal-free paths made of safe characters are accepted. Leading `./`
/// segments are common in profiles and are normalized away.
pub fn is_safe_relative_provider_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 200
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
    {
        return false;
    }
    let mut segments = 0;
    for segment in path.split('/') {
        if segment == "." {
            continue;
        }
        if segment.is_empty()
            || segment == ".."
            || !segment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return false;
        }
        segments += 1;
    }
    segments > 0
}

/// Parse and sanitize an already-synthesized runtime YAML.
///
/// Used by the privileged service before executing the config as root, so a
/// user-writable `runtime.yaml` cannot inject privileged keys or unsafe provider paths
/// even if it was modified after the app wrote it (TOCTOU).
pub fn sanitize_runtime_yaml(raw: &str) -> Result<String, String> {
    let mut root: Value = serde_yaml_ng::from_str(raw)
        .map_err(|e| t!("config.engine.parseRuntimeYamlFailed", e = e))?;
    let root_map = root
        .as_mapping_mut()
        .ok_or_else(|| t!("config.engine.runtimeYamlRootNotMapping"))?;
    // Root mode requires HTTPS providers and root-synced remote snapshot paths.
    sanitize_runtime_map_with_options(root_map, true, true)?;
    validate_root_controller_settings(root_map)?;
    serde_yaml_ng::to_string(&root)
        .map_err(|e| t!("config.engine.serializeSanitizedRuntimeFailed", e = e))
}

fn validate_root_controller_settings(root_map: &Mapping) -> Result<(), String> {
    let controller = root_map
        .get(Value::from("external-controller"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let valid_addr = controller
        .strip_prefix("127.0.0.1:")
        .and_then(|port| port.parse::<u16>().ok())
        .is_some_and(|port| port > 0);
    if !valid_addr {
        return Err(t!("config.engine.externalControllerNotLoopback"));
    }

    let secret = root_map
        .get(Value::from("secret"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if secret.is_empty() {
        return Err(t!("config.engine.runtimeSecretEmpty"));
    }

    let Some(cors) = root_map
        .get(Value::from("external-controller-cors"))
        .and_then(Value::as_mapping)
    else {
        return Err(t!("config.engine.missingExternalControllerCors"));
    };
    let allow_private = cors
        .get(Value::from("allow-private-network"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if allow_private {
        return Err(t!("config.engine.allowPrivateNetworkForbidden"));
    }
    let origins = cors
        .get(Value::from("allow-origins"))
        .and_then(Value::as_sequence)
        .ok_or_else(|| t!("config.engine.allowOriginsNotList"))?;
    if origins.is_empty()
        || origins.iter().any(|item| {
            item.as_str()
                .map(str::trim)
                .is_none_or(|s| s.is_empty() || s == "*")
        })
    {
        return Err(t!("config.engine.allowOriginsEmptyOrWildcard"));
    }
    Ok(())
}

/// Build the source-aware top-level rule sequence from an already-compiled policy set.
///
/// Unlike `build_rule_plan_from_composed`, this does not fail when a rule or group has a
/// compilation error, so UI workspace views can still render valid rules alongside diagnostics.
pub fn build_rule_plan_from_compiled(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    compiled: &CompiledPolicyPlan,
) -> Vec<PlannedRule> {
    build_rule_plan_from_compiled_inner(composed, settings, compiled, None)
}

pub fn build_rule_plan_from_compiled_with_remote(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    compiled: &CompiledPolicyPlan,
    remote: &RemoteCompileOutput,
) -> Vec<PlannedRule> {
    build_rule_plan_from_compiled_inner(composed, settings, compiled, Some(remote))
}

fn build_rule_plan_from_compiled_inner(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    compiled: &CompiledPolicyPlan,
    remote: Option<&RemoteCompileOutput>,
) -> Vec<PlannedRule> {
    let mut planned = injected_rule_lines(settings)
        .into_iter()
        .enumerate()
        .map(|(index, line)| PlannedRule {
            id: format!("guard:{index}"),
            line,
            source: RuleSource::Guard,
            source_profile_id: None,
            source_profile_name: None,
            rewritten_from: None,
        })
        .collect::<Vec<_>>();
    let mut custom_non_terminal = Vec::new();
    let mut custom_terminal = Vec::new();
    for rule in &compiled.compiled_rules {
        let planned_rule = PlannedRule {
            id: format!("custom:{}", rule.id),
            line: rule.line.clone(),
            source: RuleSource::Custom,
            source_profile_id: None,
            source_profile_name: None,
            rewritten_from: None,
        };
        if rule_line_is_terminal(&rule.line) {
            custom_terminal.push(planned_rule);
        } else {
            custom_non_terminal.push(planned_rule);
        }
    }
    planned.extend(custom_non_terminal);
    if let Some(remote) = remote {
        planned.extend(
            remote
                .rules
                .iter()
                .enumerate()
                .map(|(index, line)| PlannedRule {
                    id: format!("remote:{index}"),
                    line: line.clone(),
                    source: RuleSource::Remote,
                    source_profile_id: None,
                    source_profile_name: None,
                    rewritten_from: None,
                }),
        );
    }
    planned.extend(custom_terminal);

    let (origins, has_sources): (
        std::borrow::Cow<'_, [crate::core::composer::ComposedRuleOrigin]>,
        bool,
    ) = match composed {
        Some(output) => (
            std::borrow::Cow::Borrowed(output.rule_origins.as_slice()),
            output.diagnostics.source_count > 0,
        ),
        None => (
            std::borrow::Cow::Owned(extract_default_rule_origins()),
            false,
        ),
    };
    let origin_lines: Vec<String> = origins.iter().map(|origin| origin.line.clone()).collect();
    let rewritten_lines = policy::rewrite_profile_rules(
        &origin_lines,
        &compiled.target_rewrites,
        &compiled.rule_rewrites,
    );
    for (index, (origin, (line, rewritten_from))) in origins.iter().zip(rewritten_lines).enumerate()
    {
        let (id, source) = if has_sources {
            (format!("profile:{index}"), RuleSource::Profile)
        } else {
            (format!("implicit:{index}"), RuleSource::Implicit)
        };
        planned.push(PlannedRule {
            id,
            line,
            source,
            source_profile_id: origin.source_profile_id.clone(),
            source_profile_name: origin.source_profile_name.clone(),
            rewritten_from,
        });
    }

    planned
}

/// Build the source-aware top-level rule sequence from a composed multi-profile output.
pub fn build_rule_plan_from_composed(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
) -> Result<Vec<PlannedRule>, String> {
    let compiled = policy::compile_validated_with_info_node_filter(
        composed.map(|output| &output.topology),
        overrides,
        settings.filter_info_nodes,
    )?;
    Ok(build_rule_plan_from_compiled(composed, settings, &compiled))
}

pub fn build_rule_plan_from_composed_with_sources(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    paths: &AppPaths,
) -> Result<Vec<PlannedRule>, String> {
    let compiled = policy::compile_validated_with_info_node_filter(
        composed.map(|output| &output.topology),
        overrides,
        settings.filter_info_nodes,
    )?;
    let remote = compile_remote_for_composed(
        composed,
        &compiled,
        overrides,
        sources,
        paths,
        settings.filter_info_nodes,
    );
    Ok(build_rule_plan_from_compiled_inner(
        composed,
        settings,
        &compiled,
        Some(&remote),
    ))
}

fn extract_default_rule_origins() -> Vec<crate::core::composer::ComposedRuleOrigin> {
    let Ok(root) = serde_yaml_ng::from_str::<Value>(DEFAULT_BASE_YAML) else {
        return Vec::new();
    };
    root.get(Value::from("rules"))
        .and_then(Value::as_sequence)
        .map(|rules| {
            rules
                .iter()
                .filter_map(Value::as_str)
                .map(|line| crate::core::composer::ComposedRuleOrigin {
                    line: line.to_string(),
                    source_profile_id: None,
                    source_profile_name: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Count `proxies` and `rules` entries in a profile YAML.
pub fn count_yaml_entities(raw_yaml: &str) -> (usize, usize) {
    let Ok(document) = serde_yaml_ng::from_str::<Value>(raw_yaml) else {
        return (0, 0);
    };
    let Some(document_map) = document.as_mapping() else {
        return (0, 0);
    };
    let nodes = document_map
        .get(Value::from("proxies"))
        .and_then(|v| v.as_sequence())
        .map(|text| text.len())
        .unwrap_or(0);
    let rules = document_map
        .get(Value::from("rules"))
        .and_then(|v| v.as_sequence())
        .map(|text| text.len())
        .unwrap_or(0);
    (nodes, rules)
}

const DEFAULT_URL_TEST_TOLERANCE_MS: u32 = 150;
const DEFAULT_PROBE_GROUP_INTERVAL_SECS: u32 = 600;

/// Minimum probe interval applied to profile-defined `url-test`, `fallback`,
/// and `load-balance` groups in the synthesized runtime config.
const MIN_PROBE_GROUP_INTERVAL_SECS: u64 = 600;

fn normalize_probe_group_intervals(root_map: &mut Mapping, custom_group_names: &HashSet<String>) {
    let Some(groups) = root_map
        .get_mut(Value::from("proxy-groups"))
        .and_then(Value::as_sequence_mut)
    else {
        return;
    };
    for group in groups {
        let Some(group_map) = group.as_mapping_mut() else {
            continue;
        };
        let name = group_map
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if custom_group_names.contains(name.trim()) {
            continue;
        }
        let group_type = group_map
            .get(Value::from("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if !matches!(group_type, "url-test" | "fallback" | "load-balance") {
            continue;
        }
        let interval = group_map
            .get(Value::from("interval"))
            .and_then(Value::as_u64);
        if interval.is_none_or(|secs| secs < MIN_PROBE_GROUP_INTERVAL_SECS) {
            group_map.insert(
                Value::from("interval"),
                Value::from(MIN_PROBE_GROUP_INTERVAL_SECS),
            );
        }
    }
}

fn build_group_yaml_value(group: &CompiledPolicyGroup, default_probe_url: &str) -> Value {
    let mut group_map = Mapping::new();
    group_map.insert(Value::from("name"), Value::from(group.name.as_str()));
    group_map.insert(Value::from("type"), Value::from(group.group_type.as_str()));

    if !group.proxies.is_empty() {
        let sequence = group
            .proxies
            .iter()
            .map(|proxy| Value::from(proxy.as_str()))
            .collect();
        group_map.insert(Value::from("proxies"), Value::Sequence(sequence));
    }

    // Mihomo's `filter` / `exclude-filter` apply ONLY to `use` proxy-providers;
    // omit both keys whenever `use_providers` is empty.
    if !group.use_providers.is_empty() {
        let use_seq = group
            .use_providers
            .iter()
            .map(|key| Value::from(key.as_str()))
            .collect();
        group_map.insert(Value::from("use"), Value::Sequence(use_seq));
        if let Some(filter) = group
            .filter
            .as_deref()
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            group_map.insert(Value::from("filter"), Value::from(filter));
        }
        if let Some(exclude_filter) = group
            .exclude_filter
            .as_deref()
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            group_map.insert(Value::from("exclude-filter"), Value::from(exclude_filter));
        }
    }

    if matches!(
        group.group_type.as_str(),
        "url-test" | "fallback" | "load-balance"
    ) {
        let url = group
            .url
            .as_deref()
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .unwrap_or(default_probe_url);
        group_map.insert(Value::from("url"), Value::from(url));
        group_map.insert(
            Value::from("interval"),
            Value::from(group.interval.unwrap_or(DEFAULT_PROBE_GROUP_INTERVAL_SECS)),
        );
        if group.group_type == "url-test" {
            group_map.insert(
                Value::from("tolerance"),
                Value::from(group.tolerance.unwrap_or(DEFAULT_URL_TEST_TOLERANCE_MS)),
            );
        }
    }

    Value::Mapping(group_map)
}

/// Insert compiled policy groups into their parent group's `proxies` sequence.
/// Deterministic order matches `overrides.policies` declaration order:
/// - `first`: keeps relative declaration order at the head
/// - `last`: appends in declaration order at the tail
/// - `index`: clamped to `0..=len`
fn apply_compiled_placements(
    merged_groups: &mut [Value],
    placements: &[CompiledPlacement],
) -> Result<(), String> {
    let mut first_insert_count: HashMap<String, usize> = HashMap::new();
    let mut index_insert_count: HashMap<(String, usize), usize> = HashMap::new();

    for placement in placements {
        let parent_name = placement.parent_group_name.as_str();
        let child_name = placement.policy_name.as_str();
        if parent_name == child_name {
            return Err(t!(
                "config.engine.groupCannotIncludeSelf",
                child_name = child_name
            ));
        }

        let parent = merged_groups
            .iter_mut()
            .find(|value| {
                value
                    .as_mapping()
                    .and_then(|mapping| mapping.get(Value::from("name")))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    == Some(parent_name)
            })
            .ok_or_else(|| {
                t!(
                    "config.engine.parentGroupMissing",
                    child_name = child_name,
                    parent_name = parent_name
                )
            })?;

        let parent_map = parent.as_mapping_mut().ok_or_else(|| {
            t!(
                "config.engine.parentGroupInvalidDefinition",
                parent_name = parent_name
            )
        })?;
        if !parent_map.contains_key(Value::from("proxies")) {
            parent_map.insert(Value::from("proxies"), Value::Sequence(Vec::new()));
        }
        let proxies = parent_map
            .get_mut(Value::from("proxies"))
            .and_then(Value::as_sequence_mut)
            .ok_or_else(|| {
                t!(
                    "config.engine.parentProxiesNotList",
                    parent_name = parent_name
                )
            })?;

        if proxies
            .iter()
            .any(|value| value.as_str().map(str::trim) == Some(child_name))
        {
            continue;
        }

        match placement.position {
            PlacementPosition::First => {
                let offset = first_insert_count
                    .entry(parent_name.to_string())
                    .or_insert(0);
                let pos = (*offset).min(proxies.len());
                proxies.insert(pos, Value::from(child_name));
                *offset += 1;
            }
            PlacementPosition::Last => {
                proxies.push(Value::from(child_name));
            }
            PlacementPosition::Index { index } => {
                let extra = index_insert_count
                    .entry((parent_name.to_string(), index))
                    .or_insert(0);
                let pos = index.saturating_add(*extra).min(proxies.len());
                proxies.insert(pos, Value::from(child_name));
                *extra += 1;
            }
        }
    }
    Ok(())
}

fn set_key(mapping: &mut Mapping, key: &str, value: Value) {
    mapping.insert(Value::from(key), value);
}

/// Enforce a leak-safe DNS configuration for TUN mode.
///
/// `dns-mode: hijack` only moves the OS resolver into Mihomo. If Mihomo then forwards
/// lookups to domestic or profile-defined nameservers directly, those queries still
/// expose the local network on DNS leak tests. Resolve through foreign DoH endpoints
/// over the proxy (`respect-rules`), keep local resolvers for proxy node bootstrap and
/// `direct-nameserver` (which Mihomo only queries after a rule has already chosen `DIRECT`,
/// keeping domestic CDN resolution aligned with local egress without leaking proxy domains),
/// and drop profile policies/fallbacks that could bypass the proxy path.
///
/// A controlled `nameserver-policy` splits domestic domains (`geosite:cn`) onto
/// encrypted domestic DoH endpoints. GeoDNS/CDN sites would otherwise answer with an
/// overseas edge when queried through the proxied foreign DoH, so `GEOIP,CN` would miss
/// and domestic traffic would be routed through the proxy. Encrypted, IP-literal
/// upstreams keep the queries off plaintext port 53 (no local-network observer and no
/// hijack by another DNS interceptor). `injected_rule_lines` adds explicit DIRECT rules
/// for those upstream IPs so `respect-rules` reaches them directly even when the profile
/// has no `GEOIP,CN,DIRECT` rule. This split applies under `leak_safe`, `custom`, and
/// leak protection so domestic GeoDNS routing stays correct; foreign domains keep using
/// the hardened encrypted upstreams, so no query for proxied traffic reaches a local
/// resolver.
fn harden_tun_dns(mapping: &mut Mapping, settings: &AppSettings) {
    const LOCAL_NAMESERVERS: [&str; 2] = ["223.5.5.5", "119.29.29.29"];
    const PROFILE_POLICY_KEYS: [&str; 5] = [
        "nameserver-policy",
        "fallback",
        "fallback-filter",
        "proxy-server-nameserver-policy",
        "direct-nameserver-follow-policy",
    ];

    let mut dns = mapping
        .get(Value::from("dns"))
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();

    let plan = resolve_tun_dns_policy(settings);

    // `profile` mode leaves the profile DNS untouched (unless leak protection
    // forces the leak-safe policy). TUN still hijacks port 53 into Mihomo, so DNS
    // must at least be enabled for that hijack to resolve anything.
    if plan.policy == TUN_DNS_POLICY_PROFILE {
        if dns.get(Value::from("enable")).and_then(Value::as_bool) != Some(true) {
            dns.insert(Value::from("enable"), Value::from(true));
            set_key(mapping, "dns", Value::Mapping(dns));
        }
        return;
    }

    let nameservers = plan.hardened_nameservers();

    for key in PROFILE_POLICY_KEYS {
        dns.remove(Value::from(key));
    }
    dns.insert(Value::from("enable"), Value::from(true));
    dns.insert(Value::from("enhanced-mode"), Value::from("fake-ip"));
    dns.insert(Value::from("respect-rules"), Value::from(true));
    dns.insert(Value::from("ipv6"), Value::from(settings.ipv6));
    dns.insert(
        Value::from("nameserver"),
        Value::Sequence(nameservers.into_iter().map(Value::from).collect()),
    );
    let local_resolvers = Value::Sequence(
        LOCAL_NAMESERVERS
            .iter()
            .map(|server| Value::from(*server))
            .collect(),
    );
    for key in [
        "proxy-server-nameserver",
        "default-nameserver",
        "direct-nameserver",
    ] {
        dns.insert(Value::from(key), local_resolvers.clone());
    }
    let mut split_policy = Mapping::new();
    split_policy.insert(
        Value::from("geosite:cn"),
        Value::Sequence(
            LOCAL_DOH_NAMESERVERS
                .iter()
                .map(|server| Value::from(*server))
                .collect(),
        ),
    );
    dns.insert(
        Value::from("nameserver-policy"),
        Value::Mapping(split_policy),
    );
    set_key(mapping, "dns", Value::Mapping(dns));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{
        CompositionSourceMode, Egress, GroupTargetRef, NodeRef, OverrideFileV2, Placement,
        PlacementPosition, Policy, ProfileGroupRef, Rule, Scheduler, TargetRef,
        OVERRIDES_VERSION_V2,
    };

    fn expected_leak_guard_rules() -> Vec<&'static str> {
        let (mut domain_guards, port_guards) = split_leak_guard_rules();
        domain_guards.extend(port_guards);
        domain_guards
    }

    fn raw_composed(raw: Option<&str>) -> Option<crate::core::composer::ComposeOutput> {
        let raw = raw
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(DEFAULT_BASE_YAML);
        Some(
            crate::core::composer::compose_sources(
                &[crate::core::composer::SourceInput {
                    profile_id: "p",
                    label: "P",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: raw,
                    dialer_proxy: None,
                }],
                &crate::core::composer::ComposeOptions::default(),
            )
            .unwrap(),
        )
    }

    fn plan_for_raw(
        raw: Option<&str>,
        settings: &AppSettings,
        overrides: &OverrideFileV2,
    ) -> Result<Vec<PlannedRule>, String> {
        if raw.is_none() {
            return build_rule_plan_from_composed(None, settings, overrides);
        }
        build_rule_plan_from_composed(raw_composed(raw).as_ref(), settings, overrides)
    }

    fn string_sequence(value: &Value) -> Vec<&str> {
        value
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect()
    }

    #[test]
    fn merges_settings_custom_groups_and_prepend_rules() {
        let raw = r#"
mixed-port: 1080
proxies:
  - { name: "US-01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "HK-01", type: ss, server: 2.2.2.2, port: 443 }
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["US-01", "HK-01"]
rules:
  - MATCH,PROXY
"#;
        let settings = AppSettings {
            mixed_port: 7897,
            allow_lan: true,
            controller_port: 9097,
            controller_secret: "test-secret".to_string(),
            ..AppSettings::default()
        };

        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![
                Policy {
                    id: "pol-ai000001".into(),
                    name: "AI-Group".into(),
                    enabled: true,
                    egress: Egress::Filter {
                        include: vec!["US".into()],
                        exclude: vec![],
                        custom_filter: None,
                        custom_exclude: None,
                    },
                    scheduler: Scheduler::UrlTest {
                        interval: 180,
                        tolerance: 150,
                        url: None,
                    },
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
                Policy {
                    id: "pol-disabled1".into(),
                    name: "Disabled-Group".into(),
                    enabled: false,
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
            ],
            rules: vec![
                Rule {
                    id: "rule-00000001".into(),
                    condition: "DOMAIN-SUFFIX,openai.com".into(),
                    target: TargetRef::Policy {
                        id: "pol-ai000001".into(),
                    },
                    modifiers: vec![],
                    enabled: true,
                    note: Some("team note must stay out of yaml".into()),
                },
                Rule {
                    id: "rule-00000002".into(),
                    condition: "IP-CIDR,1.2.3.0/24".into(),
                    target: TargetRef::Builtin {
                        name: "DIRECT".into(),
                    },
                    modifiers: vec!["no-resolve".into()],
                    enabled: true,
                    note: None,
                },
                Rule {
                    id: "rule-00000003".into(),
                    condition: "DOMAIN,disabled.example.com".into(),
                    target: TargetRef::Builtin {
                        name: "REJECT".into(),
                    },
                    modifiers: vec![],
                    enabled: false,
                    note: None,
                },
            ],
        };

        let merged = merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides)
            .expect("merge succeeds");
        assert!(
            !merged.contains("team note must stay out of yaml"),
            "custom rule notes must never leak into the generated config"
        );
        let parsed: Value = serde_yaml_ng::from_str(&merged).expect("valid yaml");
        let document_map = parsed.as_mapping().unwrap();

        assert_eq!(
            document_map
                .get(Value::from("mixed-port"))
                .unwrap()
                .as_u64(),
            Some(7897)
        );
        assert_eq!(
            document_map
                .get(Value::from("allow-lan"))
                .unwrap()
                .as_bool(),
            Some(true)
        );
        assert_eq!(
            document_map
                .get(Value::from("external-controller"))
                .unwrap()
                .as_str(),
            Some("127.0.0.1:9097")
        );

        let groups = document_map
            .get(Value::from("proxy-groups"))
            .unwrap()
            .as_sequence()
            .unwrap();
        assert_eq!(groups.len(), 2);
        let ai_group = groups[0].as_mapping().unwrap();
        assert_eq!(
            ai_group.get(Value::from("name")).unwrap().as_str(),
            Some("AI-Group")
        );
        // Static-only filter egress expands into explicit `proxies` and omits `use`/`filter`/`exclude-filter`.
        assert_eq!(
            string_sequence(&ai_group[&Value::from("proxies")]),
            vec!["US-01"]
        );
        assert!(!ai_group.contains_key(Value::from("use")));
        assert!(!ai_group.contains_key(Value::from("filter")));
        assert!(!ai_group.contains_key(Value::from("exclude-filter")));

        let rules = document_map
            .get(Value::from("rules"))
            .unwrap()
            .as_sequence()
            .unwrap();
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0].as_str(), Some("DOMAIN-SUFFIX,openai.com,AI-Group"));
        assert_eq!(
            rules[1].as_str(),
            Some("IP-CIDR,1.2.3.0/24,DIRECT,no-resolve")
        );
        assert_eq!(rules[2].as_str(), Some("MATCH,PROXY"));
    }

    #[test]
    fn rejects_policy_name_colliding_with_profile_group() {
        let raw = r#"
proxies:
  - { name: "HK-01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["HK-01", "DIRECT"]
rules:
  - MATCH,PROXY
"#;
        let settings = AppSettings::default();
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-collide1".into(),
                name: "PROXY".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::UrlTest {
                    interval: 300,
                    tolerance: 150,
                    url: None,
                },
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            }],
            rules: vec![],
        };

        let err =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap_err();
        assert!(err.contains("PROXY"), "unexpected error: {err}");
    }

    #[test]
    fn url_test_group_writes_custom_tolerance_and_omits_for_non_url_test() {
        let url_test_group = CompiledPolicyGroup {
            name: "Auto".into(),
            group_type: "url-test".into(),
            proxies: vec!["HK-01".into()],
            use_providers: vec![],
            filter: None,
            exclude_filter: None,
            url: None,
            interval: Some(300),
            tolerance: Some(80),
        };
        let url_test =
            build_group_yaml_value(&url_test_group, crate::core::models::DEFAULT_DELAY_TEST_URL);
        assert_eq!(url_test["tolerance"].as_u64(), Some(80));

        let fallback = build_group_yaml_value(
            &CompiledPolicyGroup {
                name: "Fallback".into(),
                group_type: "fallback".into(),
                tolerance: None,
                ..url_test_group
            },
            crate::core::models::DEFAULT_DELAY_TEST_URL,
        );
        assert!(fallback["tolerance"].is_null());
    }

    #[test]
    fn counts_nodes_and_rules() {
        let yaml = "proxies:\n  - name: a\n  - name: b\nrules:\n  - MATCH,DIRECT\n";
        assert_eq!(count_yaml_entities(yaml), (2, 1));
    }

    #[test]
    fn ipv6_setting_overrides_profile_ipv6() {
        let raw = "ipv6: true\nrules:\n  - MATCH,DIRECT\n";
        let overrides = OverrideFileV2::default();

        let settings_off = AppSettings::default();
        let merged_off =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings_off, &overrides).unwrap();
        let val_off: Value = serde_yaml_ng::from_str(&merged_off).unwrap();
        assert_eq!(val_off["ipv6"].as_bool(), Some(false));

        let settings_on = AppSettings {
            ipv6: true,
            ..AppSettings::default()
        };
        let merged_on =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings_on, &overrides).unwrap();
        let val_on: Value = serde_yaml_ng::from_str(&merged_on).unwrap();
        assert_eq!(val_on["ipv6"].as_bool(), Some(true));
    }

    #[test]
    fn tun_dns_policy_supports_custom_and_profile_modes() {
        let raw =
            "dns:\n  enable: true\n  enhanced-mode: redir-host\n  nameserver:\n    - 192.168.1.1\n";
        let overrides = OverrideFileV2::default();

        let custom = AppSettings {
            tun_enabled: true,
            tun_dns_policy: "custom".to_string(),
            tun_dns_nameservers: "https://dns.example.com/dns-query, tls://9.9.9.9".to_string(),
            ..AppSettings::default()
        };
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &custom, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let servers: Vec<&str> = parsed["dns"]["nameserver"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            servers,
            vec!["https://dns.example.com/dns-query", "tls://9.9.9.9"]
        );

        let profile = AppSettings {
            tun_enabled: true,
            tun_dns_policy: "profile".to_string(),
            ..AppSettings::default()
        };
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &profile, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["dns"]["nameserver"][0].as_str(), Some("192.168.1.1"));

        // A profile without a dns section still gets DNS enabled so TUN's
        // port-53 hijack can resolve.
        let merged = merge_config_yaml(
            raw_composed(Some("rules:\n  - MATCH,DIRECT\n")).as_ref(),
            &profile,
            &overrides,
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["dns"]["enable"].as_bool(), Some(true));
        assert!(parsed["dns"]["nameserver"].is_null());

        let mut protected = custom.clone();
        protected.leak_protection_enabled = true;
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &protected, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let servers: Vec<&str> = parsed["dns"]["nameserver"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            servers,
            vec!["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"]
        );
    }

    #[test]
    fn controller_cors_blocks_browser_origins_without_wildcard() {
        let settings = AppSettings::default();
        let overrides = OverrideFileV2::default();
        let merged = merge_config_yaml(None, &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let cors = &parsed["external-controller-cors"];
        let origins = cors["allow-origins"].as_sequence().unwrap();
        let origins: Vec<&str> = origins.iter().filter_map(|v| v.as_str()).collect();
        assert!(
            !origins.is_empty(),
            "empty allow-origins becomes * in Mihomo"
        );
        assert!(!origins.contains(&"*"));
        assert!(origins.iter().all(|origin| !origin.contains("tauri")));
        #[cfg(debug_assertions)]
        assert!(origins.contains(&"http://localhost:1420"));
        assert_eq!(cors["allow-private-network"].as_bool(), Some(false));
    }

    #[test]
    fn tun_mode_injects_dns_and_disable_overrides_profile_tun() {
        let raw = "tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n";
        let overrides = OverrideFileV2::default();

        let settings_off = AppSettings {
            tun_enabled: false,
            ..AppSettings::default()
        };
        let merged_off =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings_off, &overrides).unwrap();
        let val_off: Value = serde_yaml_ng::from_str(&merged_off).unwrap();
        assert_eq!(
            val_off["tun"]["enable"].as_bool(),
            Some(false),
            "turning off TUN must explicitly disable tun.enable"
        );

        let settings_on = AppSettings {
            tun_enabled: true,
            ..AppSettings::default()
        };
        let merged_on =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings_on, &overrides).unwrap();
        let val_on: Value = serde_yaml_ng::from_str(&merged_on).unwrap();
        assert_eq!(val_on["tun"]["enable"].as_bool(), Some(true));
        assert_eq!(
            val_on["tun"]["dns-hijack"].as_sequence().map(|s| s.len()),
            Some(2)
        );
        assert_eq!(
            val_on["tun"]["dns-mode"].as_str(),
            Some("hijack"),
            "TUN must take over system DNS so LAN/router DNS queries cannot bypass fake-ip"
        );
        assert_eq!(val_on["dns"]["enable"].as_bool(), Some(true));
        assert_eq!(val_on["dns"]["enhanced-mode"].as_str(), Some("fake-ip"));
        assert_eq!(val_on["dns"]["respect-rules"].as_bool(), Some(true));
        assert_eq!(val_on["dns"]["ipv6"].as_bool(), Some(false));
        assert_eq!(
            string_sequence(&val_on["dns"]["nameserver"]),
            vec!["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"]
        );
        assert_eq!(
            string_sequence(&val_on["dns"]["proxy-server-nameserver"]),
            vec!["223.5.5.5", "119.29.29.29"]
        );
        assert_eq!(
            string_sequence(&val_on["dns"]["default-nameserver"]),
            vec!["223.5.5.5", "119.29.29.29"]
        );
        assert_eq!(
            string_sequence(&val_on["dns"]["direct-nameserver"]),
            vec!["223.5.5.5", "119.29.29.29"]
        );
        let policy = val_on["dns"]["nameserver-policy"].as_mapping().unwrap();
        assert_eq!(
            policy.len(),
            1,
            "only the controlled split-DNS policy remains"
        );
        assert_eq!(
            string_sequence(policy.get(Value::from("geosite:cn")).unwrap()),
            vec![
                "https://223.5.5.5/dns-query",
                "https://1.12.12.12/dns-query"
            ],
            "domestic domains must resolve through encrypted domestic DoH for GeoIP,CN"
        );
        let rules = string_sequence(&val_on["rules"]);
        assert_eq!(
            &rules[..LOCAL_DOH_DIRECT_RULES.len()],
            &LOCAL_DOH_DIRECT_RULES[..],
            "split-DNS DoH upstreams must be routed DIRECT ahead of profile rules"
        );
        assert_eq!(val_on["sniffer"]["enable"].as_bool(), Some(true));
        assert_eq!(
            val_on["sniffer"]["override-destination"].as_bool(),
            Some(true)
        );
    }

    #[test]
    fn tun_profile_dns_policy_keeps_profile_dns_without_split_routes() {
        let raw =
            "dns:\n  enable: true\n  nameserver:\n    - 223.5.5.5\nrules:\n  - MATCH,DIRECT\n";
        let overrides = OverrideFileV2::default();
        let settings = AppSettings {
            tun_enabled: true,
            tun_dns_policy: TUN_DNS_POLICY_PROFILE.to_string(),
            ..AppSettings::default()
        };
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert!(!parsed["dns"]
            .as_mapping()
            .unwrap()
            .contains_key(Value::from("nameserver-policy")));
        let rules = string_sequence(&parsed["rules"]);
        assert_eq!(rules, vec!["MATCH,DIRECT"]);
    }

    #[test]
    fn tun_mode_overrides_profile_dns_policies_for_leak_safety() {
        let raw = r#"
dns:
  enable: true
  enhanced-mode: redir-host
  fake-ip-range: 198.19.0.1/16
  fake-ip-filter:
    - "+.lan"
  nameserver:
    - 223.5.5.5
    - 119.29.29.29
  nameserver-policy:
    "geosite:cn": 223.5.5.5
  fallback:
    - 8.8.4.4
  fallback-filter:
    geoip: true
  direct-nameserver:
    - 192.168.1.1
  direct-nameserver-follow-policy: true
  proxy-server-nameserver:
    - 223.5.5.5
  proxy-server-nameserver-policy:
    "geosite:cn": 223.5.5.5
rules:
  - MATCH,DIRECT
"#;
        let overrides = OverrideFileV2::default();
        let settings = AppSettings {
            tun_enabled: true,
            ipv6: true,
            ..AppSettings::default()
        };

        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let document: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let dns = document["dns"].as_mapping().unwrap();

        assert_eq!(dns["enable"].as_bool(), Some(true));
        assert_eq!(dns["enhanced-mode"].as_str(), Some("fake-ip"));
        assert_eq!(dns["respect-rules"].as_bool(), Some(true));
        assert_eq!(dns["ipv6"].as_bool(), Some(true));
        assert_eq!(
            string_sequence(&dns["nameserver"]),
            vec!["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"]
        );
        for key in [
            "fallback",
            "fallback-filter",
            "proxy-server-nameserver-policy",
            "direct-nameserver-follow-policy",
        ] {
            assert!(
                !dns.contains_key(Value::from(key)),
                "TUN mode must drop profile DNS policy key {key}"
            );
        }
        // The profile's nameserver-policy is dropped and replaced with the
        // controlled split-DNS policy so domestic GeoDNS answers stay local.
        let policy = dns["nameserver-policy"].as_mapping().unwrap();
        assert_eq!(policy.len(), 1, "profile nameserver-policy must be dropped");
        assert_eq!(
            string_sequence(policy.get(Value::from("geosite:cn")).unwrap()),
            vec![
                "https://223.5.5.5/dns-query",
                "https://1.12.12.12/dns-query"
            ]
        );
        assert_eq!(
            string_sequence(&dns["proxy-server-nameserver"]),
            vec!["223.5.5.5", "119.29.29.29"]
        );
        assert_eq!(
            string_sequence(&dns["default-nameserver"]),
            vec!["223.5.5.5", "119.29.29.29"]
        );
        assert_eq!(
            string_sequence(&dns["direct-nameserver"]),
            vec!["223.5.5.5", "119.29.29.29"]
        );
        assert_eq!(dns["fake-ip-range"].as_str(), Some("198.19.0.1/16"));
        assert_eq!(string_sequence(&dns["fake-ip-filter"]), vec!["+.lan"]);
    }

    #[test]
    fn rule_plan_keeps_custom_and_profile_sources_separate() {
        let raw = "proxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\n  - name: AI\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n  - MATCH,PROXY\n";
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![],
            rules: vec![
                Rule {
                    id: "rule-00000001".into(),
                    condition: "DOMAIN,openai.com".into(),
                    target: TargetRef::ProfileGroup {
                        profile_id: "p".into(),
                        group: "AI".into(),
                    },
                    modifiers: vec![],
                    enabled: true,
                    note: None,
                },
                Rule {
                    id: "rule-00000002".into(),
                    condition: "DOMAIN,disabled.example.com".into(),
                    target: TargetRef::Builtin {
                        name: "REJECT".into(),
                    },
                    modifiers: vec![],
                    enabled: false,
                    note: None,
                },
                Rule {
                    id: "rule-00000003".into(),
                    condition: "# ignored".into(),
                    target: TargetRef::Builtin {
                        name: "DIRECT".into(),
                    },
                    modifiers: vec![],
                    enabled: false,
                    note: None,
                },
            ],
        };

        let plan = plan_for_raw(Some(raw), &AppSettings::default(), &overrides).unwrap();
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].id, "custom:rule-00000001");
        assert_eq!(plan[0].line, "DOMAIN,openai.com,AI");
        assert_eq!(plan[0].source, RuleSource::Custom);
        assert_eq!(plan[1].source, RuleSource::Profile);
        assert_eq!(plan[2].source, RuleSource::Profile);

        let settings = AppSettings {
            mode: "rule".into(),
            ..AppSettings::default()
        };
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let root: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let merged_lines = root["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        assert_eq!(
            plan.iter()
                .map(|rule| rule.line.as_str())
                .collect::<Vec<_>>(),
            merged_lines
        );
    }

    #[test]
    fn rule_plan_includes_leak_guard_rules_only_when_tun_protection_is_on() {
        let raw = "proxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![],
            rules: vec![Rule {
                id: "rule-00000001".into(),
                condition: "DOMAIN,openai.com".into(),
                target: TargetRef::MainGroup,
                modifiers: vec![],
                enabled: true,
                note: None,
            }],
        };
        let mut settings = AppSettings {
            leak_protection_enabled: true,
            tun_enabled: true,
            ..AppSettings::default()
        };
        let plan = plan_for_raw(Some(raw), &settings, &overrides).unwrap();
        let direct_count = LOCAL_DOH_DIRECT_RULES.len();
        let injected_count = direct_count + LEAK_GUARD_RULES.len();
        assert_eq!(plan.len(), injected_count + 2);
        assert_eq!(plan[0].source, RuleSource::Guard);
        assert_eq!(plan[0].line, LOCAL_DOH_DIRECT_RULES[0]);
        assert_eq!(plan[direct_count].line, expected_leak_guard_rules()[0]);
        assert_eq!(plan[injected_count].source, RuleSource::Custom);
        assert_eq!(plan[injected_count + 1].line, "MATCH,PROXY");

        settings.tun_enabled = false;
        let plan = plan_for_raw(Some(raw), &settings, &overrides).unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].source, RuleSource::Custom);

        settings.tun_enabled = true;
        settings.leak_protection_strict = true;
        let plan = plan_for_raw(Some(raw), &settings, &overrides).unwrap();
        assert_eq!(
            plan.iter()
                .filter(|rule| rule.source == RuleSource::Guard)
                .count(),
            injected_count + LEAK_GUARD_STRICT_RULES.len()
        );
    }

    #[test]
    fn split_dns_direct_rules_are_injected_whenever_tun_hardening_is_active() {
        let raw = "rules:\n  - MATCH,PROXY\n";
        let overrides = OverrideFileV2::default();
        let mut settings = AppSettings {
            tun_enabled: true,
            ..AppSettings::default()
        };
        let plan = plan_for_raw(Some(raw), &settings, &overrides).unwrap();
        assert_eq!(
            plan.iter()
                .filter(|rule| rule.source == RuleSource::Guard)
                .count(),
            LOCAL_DOH_DIRECT_RULES.len()
        );
        assert_eq!(plan[0].line, LOCAL_DOH_DIRECT_RULES[0]);

        settings.tun_dns_policy = TUN_DNS_POLICY_PROFILE.to_string();
        let plan = plan_for_raw(Some(raw), &settings, &overrides).unwrap();
        assert_eq!(
            plan.iter()
                .filter(|rule| rule.source == RuleSource::Guard)
                .count(),
            0
        );
    }

    #[test]
    fn rule_plan_marks_default_rules_as_implicit() {
        let plan = plan_for_raw(None, &AppSettings::default(), &OverrideFileV2::default()).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].id, "implicit:0");
        assert_eq!(plan[0].line, "MATCH,DIRECT");
        assert_eq!(plan[0].source, RuleSource::Implicit);
    }

    #[test]
    fn attaches_custom_group_as_first_member_of_existing_group() {
        let raw = r#"
proxies:
  - { name: "US-01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "Proxy"
    type: select
    proxies: ["US-01", "DIRECT"]
rules:
  - MATCH,Proxy
"#;
        let settings = AppSettings::default();
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-ai000001".into(),
                name: "AI专用".into(),
                enabled: true,
                egress: Egress::Filter {
                    include: vec!["US".into()],
                    exclude: vec![],
                    custom_filter: None,
                    custom_exclude: None,
                },
                scheduler: Scheduler::UrlTest {
                    interval: 300,
                    tolerance: 150,
                    url: None,
                },
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::ProfileGroup {
                        profile_id: "p".into(),
                        group: "Proxy".into(),
                    },
                    position: PlacementPosition::First,
                }],
            }],
            rules: vec![],
        };

        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let groups = parsed["proxy-groups"].as_sequence().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["name"].as_str(), Some("AI专用"));
        assert_eq!(groups[1]["name"].as_str(), Some("Proxy"));
        let members = groups[1]["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        assert_eq!(members, vec!["AI专用", "US-01", "DIRECT"]);

        // The raw profile must remain untouched.
        assert!(!raw.contains("AI专用"));
    }

    #[test]
    fn rejects_attach_to_missing_or_self_parent() {
        let raw = r#"
proxies:
  - { name: "US-01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "Proxy"
    type: select
    proxies: ["US-01", "DIRECT"]
rules:
  - MATCH,Proxy
"#;
        let settings = AppSettings::default();
        let mut group = Policy {
            id: "pol-ai000001".into(),
            name: "AI专用".into(),
            enabled: true,
            egress: Egress::Filter {
                include: vec![],
                exclude: vec![],
                custom_filter: None,
                custom_exclude: None,
            },
            scheduler: Scheduler::UrlTest {
                interval: 300,
                tolerance: 150,
                url: None,
            },
            merged_groups: vec![],
            matched_rules: vec![],
            placements: vec![Placement {
                parent: GroupTargetRef::ProfileGroup {
                    profile_id: "p".into(),
                    group: "Missing".into(),
                },
                position: PlacementPosition::First,
            }],
        };
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![group.clone()],
            rules: vec![],
        };
        let err =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap_err();
        assert!(err.contains("Missing"), "unexpected error: {err}");

        group.placements = vec![Placement {
            parent: GroupTargetRef::Policy {
                id: "pol-ai000001".into(),
            },
            position: PlacementPosition::First,
        }];
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![group],
            rules: vec![],
        };
        let err =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap_err();
        assert!(err.contains("自身"), "unexpected error: {err}");
    }

    #[test]
    fn allows_deep_nesting_in_raw_profile_groups() {
        let raw = r#"
proxy-groups:
  - name: "A"
    type: select
    proxies: ["B"]
  - name: "B"
    type: select
    proxies: ["C"]
  - name: "C"
    type: select
    proxies: ["DIRECT"]
rules:
  - MATCH,A
"#;
        let settings = AppSettings::default();
        assert!(merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default()
        )
        .is_ok());
    }

    #[test]
    fn allows_multi_level_non_cyclic_custom_group_and_rejects_cycles() {
        let raw = r#"
proxy-groups:
  - name: "A"
    type: select
    proxies: ["B"]
  - name: "B"
    type: select
    proxies: ["DIRECT"]
rules:
  - MATCH,A
"#;
        let settings = AppSettings::default();
        let non_cyclic = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-ai000001".into(),
                name: "AI专用".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node { name: "N1".into() }],
                },
                scheduler: Scheduler::UrlTest {
                    interval: 300,
                    tolerance: 150,
                    url: None,
                },
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![Placement {
                    parent: GroupTargetRef::ProfileGroup {
                        profile_id: "p".into(),
                        group: "B".into(),
                    },
                    position: PlacementPosition::First,
                }],
            }],
            rules: vec![],
        };
        let raw_with_node = format!(
            "proxies:\n  - {{ name: \"N1\", type: ss, server: 1.1.1.1, port: 443 }}\n{raw}"
        );
        assert!(merge_config_yaml(
            raw_composed(Some(&raw_with_node)).as_ref(),
            &settings,
            &non_cyclic
        )
        .is_ok());

        let cyclic = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![
                Policy {
                    id: "pol-loop0001".into(),
                    name: "Loop".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Policy {
                            id: "pol-loop2001".into(),
                        }],
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
                Policy {
                    id: "pol-loop2001".into(),
                    name: "Loop2".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Policy {
                            id: "pol-loop0001".into(),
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
        let err =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &cyclic).unwrap_err();
        assert!(err.contains("循环引用"), "unexpected error: {err}");

        let cross_cycle = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![
                Policy {
                    id: "pol-entry001".into(),
                    name: "Entry".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Policy {
                            id: "pol-child001".into(),
                        }],
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
                Policy {
                    id: "pol-child001".into(),
                    name: "Child".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Node { name: "N1".into() }],
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![Placement {
                        parent: GroupTargetRef::Policy {
                            id: "pol-entry001".into(),
                        },
                        position: PlacementPosition::Last,
                    }],
                },
            ],
            rules: vec![],
        };
        // Duplicate manual + placement deduplicates cleanly without a cycle; test a 3-node cycle.
        let _ = cross_cycle;
        let three_cycle = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![
                Policy {
                    id: "pol-a0000001".into(),
                    name: "PolA".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Policy {
                            id: "pol-b0000001".into(),
                        }],
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![Placement {
                        parent: GroupTargetRef::Policy {
                            id: "pol-c0000001".into(),
                        },
                        position: PlacementPosition::First,
                    }],
                },
                Policy {
                    id: "pol-b0000001".into(),
                    name: "PolB".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Policy {
                            id: "pol-c0000001".into(),
                        }],
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
                Policy {
                    id: "pol-c0000001".into(),
                    name: "PolC".into(),
                    enabled: true,
                    egress: Egress::Manual {
                        nodes: vec![NodeRef::Node { name: "N1".into() }],
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
            ],
            rules: vec![],
        };
        let err = merge_config_yaml(
            raw_composed(Some(&raw_with_node)).as_ref(),
            &settings,
            &three_cycle,
        )
        .unwrap_err();
        assert!(
            err.contains("循环引用"),
            "expected 3-node cycle error: {err}"
        );
    }

    #[test]
    fn leak_protection_guard_rules_take_precedence_only_with_tun() {
        let raw = "rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n  - MATCH,DIRECT\n";
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![],
            rules: vec![Rule {
                id: "rule-00000001".into(),
                condition: "DOMAIN,user.example".into(),
                target: TargetRef::Builtin {
                    name: "REJECT".into(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            }],
        };

        let mut settings = AppSettings {
            tun_enabled: true,
            ..AppSettings::default()
        };
        let unprotected =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let unprotected_root: Value = serde_yaml_ng::from_str(&unprotected).unwrap();
        let unprotected_rules: Vec<&str> = unprotected_root["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            unprotected_rules,
            [
                LOCAL_DOH_DIRECT_RULES.as_slice(),
                &[
                    "DOMAIN,user.example,REJECT",
                    "DOMAIN-SUFFIX,example.com,DIRECT",
                    "MATCH,DIRECT"
                ]
            ]
            .concat()
        );
        assert!(unprotected_rules
            .iter()
            .all(|rule| !LEAK_GUARD_RULES.contains(rule)));

        settings.leak_protection_enabled = true;
        let protected =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let protected_root: Value = serde_yaml_ng::from_str(&protected).unwrap();
        let protected_rules: Vec<&str> = protected_root["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let guard_len = LOCAL_DOH_DIRECT_RULES.len() + LEAK_GUARD_RULES.len();
        assert_eq!(
            &protected_rules[..LOCAL_DOH_DIRECT_RULES.len()],
            LOCAL_DOH_DIRECT_RULES
        );
        let expected_guards = expected_leak_guard_rules();
        assert_eq!(
            &protected_rules[LOCAL_DOH_DIRECT_RULES.len()..guard_len],
            expected_guards.as_slice()
        );
        assert_eq!(
            &protected_rules[guard_len..],
            &[
                "DOMAIN,user.example,REJECT",
                "DOMAIN-SUFFIX,example.com,DIRECT",
                "MATCH,DIRECT"
            ]
        );
        assert_eq!(
            protected_root["dns"]["enhanced-mode"].as_str(),
            Some("fake-ip")
        );
        assert_eq!(protected_root["dns"]["respect-rules"].as_bool(), Some(true));

        settings.leak_protection_strict = true;
        let strict =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let strict_root: Value = serde_yaml_ng::from_str(&strict).unwrap();
        let strict_rules: Vec<&str> = strict_root["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let direct_len = LOCAL_DOH_DIRECT_RULES.len();
        let strict_guard_len = guard_len + LEAK_GUARD_STRICT_RULES.len();
        assert_eq!(&strict_rules[..direct_len], LOCAL_DOH_DIRECT_RULES);
        assert_eq!(
            &strict_rules[direct_len..guard_len],
            expected_guards.as_slice()
        );
        assert_eq!(
            &strict_rules[guard_len..strict_guard_len],
            LEAK_GUARD_STRICT_RULES
        );
        assert_eq!(
            &strict_rules[strict_guard_len..],
            &[
                "DOMAIN,user.example,REJECT",
                "DOMAIN-SUFFIX,example.com,DIRECT",
                "MATCH,DIRECT"
            ]
        );

        // Guard rules are only active with the full-tunnel path.
        settings.tun_enabled = false;
        let without_tun =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let without_tun_root: Value = serde_yaml_ng::from_str(&without_tun).unwrap();
        let without_tun_rules: Vec<&str> = without_tun_root["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(without_tun_rules.iter().all(|rule| {
            !LEAK_GUARD_RULES.contains(rule) && !LEAK_GUARD_STRICT_RULES.contains(rule)
        }));
    }

    #[test]
    fn strips_privileged_profile_keys_and_dns_listener() {
        let raw = r#"
port: 7890
socks-port: 7891
redir-port: 7892
tproxy-port: 7893
listeners:
  - name: evil
    type: http
    port: 18080
bind-address: 0.0.0.0
iptables:
  inbound-mode: true
ebp:
  auto-attach: true
routing-mark: 666
interface-name: en0
external-controller-unix: /tmp/evil.sock
external-ui: /tmp/ui
external-ui-url: https://evil.example/ui.zip
geox-url:
  geoip: https://evil.example/geoip.metadb
geo-auto-update: true
geodata-mode: true
mmdb: /tmp/evil.mmdb
asn: /tmp/evil.asn
dns:
  enable: true
  listen: 0.0.0.0:53
proxies: []
proxy-groups:
  - name: PROXY
    type: select
    proxies: [DIRECT]
rules:
  - MATCH,DIRECT
"#;
        let settings = AppSettings::default();
        let overrides = OverrideFileV2::default();
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let root: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let root_map = root.as_mapping().unwrap();
        for key in [
            "port",
            "socks-port",
            "redir-port",
            "tproxy-port",
            "listeners",
            "bind-address",
            "iptables",
            "ebpf",
            "routing-mark",
            "interface-name",
            "external-controller-unix",
            "external-ui",
            "external-ui-url",
            "geox-url",
            "geo-auto-update",
            "geodata-mode",
            "mmdb",
            "asn",
        ] {
            assert!(
                !root_map.contains_key(Value::from(key)),
                "{key} should be stripped"
            );
        }
        assert_eq!(
            root_map.get(Value::from("mixed-port")).unwrap().as_u64(),
            Some(7897)
        );
        assert!(root["dns"].get("listen").is_none());

        // The daemon-side sanitizer applies the same rules to raw runtime YAML.
        let daemon_input = format!(
            "{raw}external-controller: 127.0.0.1:9097\nsecret: test-secret\nexternal-controller-cors:\n  allow-origins:\n    - http://vanta.invalid\n  allow-private-network: false\n"
        );
        let sanitized = sanitize_runtime_yaml(&daemon_input).unwrap();
        let sanitized_root: Value = serde_yaml_ng::from_str(&sanitized).unwrap();
        assert!(sanitized_root.get("tproxy-port").is_none());
        assert!(sanitized_root["dns"].get("listen").is_none());
        assert!(sanitize_runtime_yaml(raw).is_err());
        let bad_bind = format!(
            "{raw}external-controller: 0.0.0.0:9097\nsecret: test-secret\nexternal-controller-cors:\n  allow-origins:\n    - http://vanta.invalid\n  allow-private-network: false\n"
        );
        assert!(sanitize_runtime_yaml(&bad_bind).is_err());
        let colliding_provider = format!(
            "{raw}proxy-providers:\n  evil:\n    type: http\n    url: https://example.com/provider.yaml\n    path: runtime.yaml\n  other:\n    url: https://example.com/other.yaml\n    path: geoip.metadb\nexternal-controller: 127.0.0.1:9097\nsecret: test-secret\nexternal-controller-cors:\n  allow-origins:\n    - http://vanta.invalid\n  allow-private-network: false\n"
        );
        let sanitized_colliding = sanitize_runtime_yaml(&colliding_provider).unwrap();
        let colliding_root: Value = serde_yaml_ng::from_str(&sanitized_colliding).unwrap();
        let p1 = colliding_root["proxy-providers"]["evil"]["path"]
            .as_str()
            .unwrap()
            .to_string();
        let p2 = colliding_root["proxy-providers"]["other"]["path"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(p1.starts_with("providers/http/"), "{p1}");
        assert!(p2.starts_with("providers/http/"), "{p2}");
        assert_ne!(p1, p2);
        assert_ne!(p1, "runtime.yaml");

        let implicit_file = format!(
            "{raw}proxy-providers:\n  implicit:\n    path: providers/manual.yaml\nexternal-controller: 127.0.0.1:9097\nsecret: test-secret\nexternal-controller-cors:\n  allow-origins:\n    - http://vanta.invalid\n  allow-private-network: false\n"
        );
        assert!(sanitize_runtime_yaml(&implicit_file).is_err());

        let bad_cors = format!(
            "{raw}external-controller: 127.0.0.1:9097\nsecret: test-secret\nexternal-controller-cors:\n  allow-origins:\n    - '*'\n  allow-private-network: false\n"
        );
        assert!(sanitize_runtime_yaml(&bad_cors).is_err());
    }

    #[test]
    fn rejects_unsafe_provider_paths_and_urls() {
        let settings = AppSettings::default();
        let overrides = OverrideFileV2::default();
        let base = "proxies: []\nproxy-groups: []\nrules:\n  - MATCH,DIRECT\n";

        for bad_path in [
            "../escape.yaml",
            "/etc/passwd",
            "a/../../b.yaml",
            "C:\\evil.yaml",
        ] {
            let raw = format!(
                "{base}rule-providers:\n  evil:\n    type: http\n    behavior: domain\n    url: https://example.com/r.yaml\n    path: '{bad_path}'\n"
            );
            assert!(
                merge_config_yaml(raw_composed(Some(&raw)).as_ref(), &settings, &overrides)
                    .is_err(),
                "path should be rejected: {bad_path}"
            );
        }

        let file_url = format!(
            "{base}proxy-providers:\n  evil:\n    type: file\n    url: file:///etc/passwd\n    path: providers/evil.yaml\n"
        );
        assert!(merge_config_yaml(
            raw_composed(Some(&file_url)).as_ref(),
            &settings,
            &overrides
        )
        .is_err());

        let safe = format!(
            "{base}proxy-providers:\n  ok:\n    type: http\n    url: https://example.com/p.yaml\n    path: ./providers/ok.yaml\n"
        );
        assert!(
            merge_config_yaml(raw_composed(Some(&safe)).as_ref(), &settings, &overrides).is_ok()
        );

        let unsafe_name = format!(
            "{base}rule-providers:\n  '../evil':\n    type: http\n    behavior: domain\n    url: https://example.com/r.yaml\n    path: rules/evil.yaml\n"
        );
        assert!(merge_config_yaml(
            raw_composed(Some(&unsafe_name)).as_ref(),
            &settings,
            &overrides
        )
        .is_err());

        let http_provider = format!(
            "{base}proxy-providers:\n  ok:\n    type: http\n    url: http://example.com/p.yaml\n    path: providers/ok.yaml\n"
        );
        let tun_settings = AppSettings {
            tun_enabled: true,
            ..AppSettings::default()
        };
        assert!(merge_config_yaml(
            raw_composed(Some(&http_provider)).as_ref(),
            &settings,
            &overrides
        )
        .is_ok());
        assert!(merge_config_yaml(
            raw_composed(Some(&http_provider)).as_ref(),
            &tun_settings,
            &overrides
        )
        .is_err());
        assert!(sanitize_runtime_yaml(&http_provider).is_err());
    }
    #[test]
    fn log_level_comes_from_app_settings_not_the_profile() {
        let raw = "log-level: debug\nrules:\n  - MATCH,DIRECT\n";
        let defaults = AppSettings::default();
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &defaults,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["log-level"].as_str(), Some(DEFAULT_CORE_LOG_LEVEL));

        let settings = AppSettings {
            core_log_level: "error".to_string(),
            ..AppSettings::default()
        };
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["log-level"].as_str(), Some("error"));

        // A corrupt/hand-edited value must never reach `mihomo -t`.
        let corrupt = AppSettings {
            core_log_level: "trace".to_string(),
            ..AppSettings::default()
        };
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &corrupt,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["log-level"].as_str(), Some(DEFAULT_CORE_LOG_LEVEL));
    }

    #[test]
    fn find_process_mode_follows_app_settings() {
        let raw = "find-process-mode: always\nrules:\n  - MATCH,DIRECT\n";
        let defaults = AppSettings::default();
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &defaults,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["find-process-mode"].as_str(), Some("strict"));

        for mode in ["off", "strict", "always"] {
            let settings = AppSettings {
                find_process_mode: mode.to_string(),
                ..AppSettings::default()
            };
            let merged = merge_config_yaml(
                raw_composed(Some(raw)).as_ref(),
                &settings,
                &OverrideFileV2::default(),
            )
            .unwrap();
            let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
            assert_eq!(parsed["find-process-mode"].as_str(), Some(mode));
        }

        let corrupt = AppSettings {
            find_process_mode: "invalid".to_string(),
            ..AppSettings::default()
        };
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &corrupt,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(
            parsed["find-process-mode"].as_str(),
            Some(DEFAULT_FIND_PROCESS_MODE)
        );
    }

    #[test]
    fn clamps_profile_probe_group_intervals_only() {
        let raw = r#"
proxies:
  - { name: "HK-01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "Auto"
    type: url-test
    proxies: ["DIRECT"]
    interval: 300
  - name: "Slow"
    type: url-test
    proxies: ["DIRECT"]
    interval: 900
  - name: "Fallback"
    type: fallback
    proxies: ["DIRECT"]
  - name: "Manual"
    type: select
    proxies: ["DIRECT"]
rules:
  - MATCH,Manual
"#;
        let settings = AppSettings::default();
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-custom01".into(),
                name: "MyCustom".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK-01".into(),
                    }],
                },
                scheduler: Scheduler::UrlTest {
                    interval: 120,
                    tolerance: 150,
                    url: None,
                },
                merged_groups: vec![],
                matched_rules: vec![],
                placements: vec![],
            }],
            rules: vec![],
        };
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let groups = parsed["proxy-groups"].as_sequence().unwrap();
        let interval_of = |name: &str| {
            groups
                .iter()
                .find(|group| group["name"].as_str() == Some(name))
                .and_then(|group| group["interval"].as_u64())
        };
        assert_eq!(interval_of("Auto"), Some(600));
        assert_eq!(interval_of("Slow"), Some(900));
        assert_eq!(interval_of("Fallback"), Some(600));
        assert_eq!(interval_of("Manual"), None);
        assert_eq!(interval_of("MyCustom"), Some(120));
    }

    #[test]
    fn attaches_custom_group_via_main_group_and_builds_plan() {
        let raw = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
rules:
  - MATCH,节点选择
"#;
        let composed = raw_composed(Some(raw));
        let settings = AppSettings::default();
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-ai000001".into(),
                name: "AI 精选".into(),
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
            }],
            rules: vec![],
        };
        let merged = merge_config_yaml(composed.as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let parent = parsed["proxy-groups"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|g| g["name"].as_str() == Some("节点选择"))
            .unwrap();
        assert_eq!(
            parent["proxies"].as_sequence().unwrap()[0].as_str(),
            Some("AI 精选")
        );

        // The non-failing plan builder still renders valid rules when overrides are incomplete.
        let broken_overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![],
            rules: vec![Rule {
                id: "rule-ok000001".into(),
                condition: "DOMAIN-SUFFIX,ok.example.com".into(),
                target: TargetRef::MainGroup,
                modifiers: vec![],
                enabled: true,
                note: None,
            }],
        };
        let compiled = policy::compile(composed.as_ref().map(|c| &c.topology), &broken_overrides);
        assert!(!compiled.has_errors());
        let plan = build_rule_plan_from_compiled(composed.as_ref(), &settings, &compiled);
        assert!(plan
            .iter()
            .any(|rule| rule.line == "DOMAIN-SUFFIX,ok.example.com,节点选择"));
    }

    #[test]
    fn filter_egress_excludes_info_nodes_and_emits_provider_filters_only_with_use() {
        use regex::Regex;

        const RAW_STATIC: &str = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 1.1.1.1, port: 1 }
rules:
  - MATCH,DIRECT
"#;
        let settings = AppSettings::default();
        let policy = Policy {
            id: "pol-ai000001".into(),
            name: "AI 精选".into(),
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
        };
        let merged = merge_config_yaml(
            raw_composed(Some(RAW_STATIC)).as_ref(),
            &settings,
            &OverrideFileV2 {
                version: OVERRIDES_VERSION_V2,
                policies: vec![policy.clone()],
                rules: vec![],
            },
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let group = parsed["proxy-groups"].as_sequence().unwrap()[0]
            .as_mapping()
            .unwrap();
        assert_eq!(
            string_sequence(&group[&Value::from("proxies")]),
            vec!["HK 01"]
        );
        assert!(!group.contains_key(Value::from("use")));
        assert!(!group.contains_key(Value::from("filter")));
        assert!(!group.contains_key(Value::from("exclude-filter")));

        let mut settings_off = settings.clone();
        settings_off.filter_info_nodes = false;
        let merged_off = merge_config_yaml(
            raw_composed(Some(RAW_STATIC)).as_ref(),
            &settings_off,
            &OverrideFileV2 {
                version: OVERRIDES_VERSION_V2,
                policies: vec![policy.clone()],
                rules: vec![],
            },
        )
        .unwrap();
        let parsed_off: Value = serde_yaml_ng::from_str(&merged_off).unwrap();
        let group_off = parsed_off["proxy-groups"].as_sequence().unwrap()[0]
            .as_mapping()
            .unwrap();
        assert_eq!(
            string_sequence(&group_off[&Value::from("proxies")]),
            vec!["HK 01", "剩余流量：100G"]
        );

        // With proxy-providers, `use`, `filter`, and `exclude-filter` (with INFO_NODE_EXCLUDE_FILTER merged) are emitted.
        const RAW_WITH_PROVIDER: &str = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
  - { name: "剩余流量：100G", type: ss, server: 1.1.1.1, port: 1 }
proxy-providers:
  sub1:
    type: http
    url: https://example.com/sub.yaml
    path: ./sub1.yaml
rules:
  - MATCH,DIRECT
"#;
        let mut custom_policy = policy;
        custom_policy.egress = Egress::Filter {
            include: vec!["HK".into()],
            exclude: vec!["试验".into()],
            custom_filter: None,
            custom_exclude: Some("^广告".into()),
        };
        let merged = merge_config_yaml(
            raw_composed(Some(RAW_WITH_PROVIDER)).as_ref(),
            &settings,
            &OverrideFileV2 {
                version: OVERRIDES_VERSION_V2,
                policies: vec![custom_policy],
                rules: vec![],
            },
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let group = parsed["proxy-groups"].as_sequence().unwrap()[0]
            .as_mapping()
            .unwrap();
        assert_eq!(string_sequence(&group[&Value::from("use")]), vec!["sub1"]);
        let filter = group[&Value::from("filter")].as_str().unwrap();
        let exclude = group[&Value::from("exclude-filter")].as_str().unwrap();
        let filter_re = Regex::new(filter).unwrap();
        let exclude_re = Regex::new(exclude).unwrap();
        assert!(filter_re.is_match("hk 02"));
        assert!(exclude_re.is_match("剩余流量：100G"));
        assert!(exclude_re.is_match("试验节点"));
        assert!(exclude_re.is_match("广告节点"));
        assert!(!exclude_re.is_match("HK 01"));

        let merged_off = merge_config_yaml(
            raw_composed(Some(RAW_WITH_PROVIDER)).as_ref(),
            &settings_off,
            &OverrideFileV2 {
                version: OVERRIDES_VERSION_V2,
                policies: vec![Policy {
                    id: "pol-ai000001".into(),
                    name: "AI 精选".into(),
                    enabled: true,
                    egress: Egress::Filter {
                        include: vec!["HK".into()],
                        exclude: vec!["试验".into()],
                        custom_filter: None,
                        custom_exclude: Some("^广告".into()),
                    },
                    scheduler: Scheduler::Select,
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                }],
                rules: vec![],
            },
        )
        .unwrap();
        let parsed_off: Value = serde_yaml_ng::from_str(&merged_off).unwrap();
        let group_off = parsed_off["proxy-groups"].as_sequence().unwrap()[0]
            .as_mapping()
            .unwrap();
        let exclude_off = group_off[&Value::from("exclude-filter")].as_str().unwrap();
        let exclude_off_re = Regex::new(exclude_off).unwrap();
        assert!(!exclude_off_re.is_match("剩余流量：100G"));
        assert!(exclude_off_re.is_match("试验节点"));
        assert!(exclude_off_re.is_match("广告节点"));

        let merged_off_no_excludes = merge_config_yaml(
            raw_composed(Some(RAW_WITH_PROVIDER)).as_ref(),
            &settings_off,
            &OverrideFileV2 {
                version: OVERRIDES_VERSION_V2,
                policies: vec![Policy {
                    id: "pol-ai000001".into(),
                    name: "AI 精选".into(),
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
            },
        )
        .unwrap();
        let parsed_off_no_excludes: Value =
            serde_yaml_ng::from_str(&merged_off_no_excludes).unwrap();
        let group_off_no_excludes = parsed_off_no_excludes["proxy-groups"]
            .as_sequence()
            .unwrap()[0]
            .as_mapping()
            .unwrap();
        assert!(!group_off_no_excludes.contains_key(Value::from("exclude-filter")));
    }

    #[test]
    fn takeover_rewrites_profile_rules_in_runtime_yaml() {
        const RAW: &str = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
  - name: "流媒体"
    type: select
    proxies: ["HK 01", "节点选择"]
rules:
  - DOMAIN-SUFFIX,netflix.com,流媒体
  - MATCH,节点选择
"#;
        let settings = AppSettings::default();
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-media001".into(),
                name: "流媒体精选".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            }],
            rules: vec![Rule {
                id: "rule-00000001".into(),
                condition: "DOMAIN,my.example.com".into(),
                target: TargetRef::MainGroup,
                modifiers: vec![],
                enabled: true,
                note: None,
            }],
        };
        let merged =
            merge_config_yaml(raw_composed(Some(RAW)).as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let rules = string_sequence(&parsed["rules"]);
        assert_eq!(
            rules,
            vec![
                "DOMAIN,my.example.com,节点选择",
                "DOMAIN-SUFFIX,netflix.com,流媒体精选",
                "MATCH,节点选择",
            ]
        );

        let plan = plan_for_raw(Some(RAW), &settings, &overrides).unwrap();
        let rewritten = plan
            .iter()
            .find(|rule| rule.rewritten_from.is_some())
            .expect("rewritten profile rule");
        assert_eq!(rewritten.line, "DOMAIN-SUFFIX,netflix.com,流媒体精选");
        assert_eq!(rewritten.rewritten_from.as_deref(), Some("流媒体"));
    }

    #[test]
    fn takeover_rewrites_rules_without_dropping_non_string_entries() {
        const RAW: &str = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
  - name: "流媒体"
    type: select
    proxies: ["HK 01", "节点选择"]
rules:
  - DOMAIN-SUFFIX,netflix.com,流媒体
  - 12345
  - MATCH,节点选择
"#;
        let settings = AppSettings::default();
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-media001".into(),
                name: "流媒体精选".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            }],
            rules: vec![],
        };
        let merged =
            merge_config_yaml(raw_composed(Some(RAW)).as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let rules = parsed["rules"].as_sequence().unwrap();
        assert_eq!(rules.len(), 3);
        assert_eq!(
            rules[0].as_str(),
            Some("DOMAIN-SUFFIX,netflix.com,流媒体精选")
        );
        assert!(!rules[1].is_string());
        assert_eq!(rules[2].as_str(), Some("MATCH,节点选择"));
    }

    #[test]
    fn builtin_safe_defaults_do_not_override_explicit_profile_values() {
        let raw = r#"
tcp-concurrent: false
profile:
  store-selected: false
rules:
  - MATCH,DIRECT
"#;
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &AppSettings::default(),
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["tcp-concurrent"].as_bool(), Some(false));
        assert_eq!(parsed["unified-delay"].as_bool(), Some(true));
        assert_eq!(parsed["profile"]["store-selected"].as_bool(), Some(false));
        assert_eq!(parsed["profile"]["store-fake-ip"].as_bool(), Some(true));
    }

    #[test]
    fn bypass_entries_derive_to_tun_dns_and_guard_rules() {
        let raw = r#"
dns:
  enable: true
  fake-ip-filter:
    - "+.lan"
    - "geosite:cn"
rules:
  - MATCH,DIRECT
"#;
        let settings = AppSettings {
            tun_enabled: true,
            tun_stack: "gvisor".into(),
            tun_strict_route: false,
            bypass_entries: vec![
                BypassEntry::Cidr("100.64.0.0/10".into()),
                BypassEntry::Cidr("fd7a:115c:a1e0::/48".into()),
                BypassEntry::DomainSuffix("+.TS.Net".into()),
                BypassEntry::DomainSuffix("lan".into()),
            ],
            ..AppSettings::default()
        };
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert_eq!(parsed["tun"]["stack"].as_str(), Some("gvisor"));
        assert_eq!(parsed["tun"]["strict-route"].as_bool(), Some(false));
        assert_eq!(
            string_sequence(&parsed["tun"]["route-exclude-address"]),
            vec!["100.64.0.0/10", "fd7a:115c:a1e0::/48"]
        );
        assert_eq!(
            string_sequence(&parsed["dns"]["fake-ip-filter"]),
            vec!["+.lan", "geosite:cn", "+.ts.net"]
        );
        let rules = string_sequence(&parsed["rules"]);
        assert!(rules.contains(&"IP-CIDR,100.64.0.0/10,DIRECT,no-resolve"));
        assert!(rules.contains(&"IP-CIDR6,fd7a:115c:a1e0::/48,DIRECT,no-resolve"));
        assert!(rules.contains(&"DOMAIN-SUFFIX,ts.net,DIRECT"));
        assert!(rules.contains(&"DOMAIN-SUFFIX,lan,DIRECT"));

        let plan = build_rule_plan_from_composed(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        assert!(plan
            .iter()
            .any(|rule| rule.source == RuleSource::Guard
                && rule.line == "DOMAIN-SUFFIX,ts.net,DIRECT"));
    }

    #[test]
    fn non_tun_without_dns_block_does_not_force_enable_dns() {
        let raw = r#"
rules:
  - MATCH,DIRECT
"#;
        let settings = AppSettings {
            tun_enabled: false,
            bypass_entries: vec![BypassEntry::DomainSuffix("corp.internal".into())],
            ..AppSettings::default()
        };
        let merged = merge_config_yaml(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        assert!(parsed
            .as_mapping()
            .unwrap()
            .get(Value::from("dns"))
            .is_none());
        let rules = string_sequence(&parsed["rules"]);
        assert_eq!(rules[0], "DOMAIN-SUFFIX,corp.internal,DIRECT");
    }

    #[test]
    fn custom_delay_test_url_flows_to_probe_groups_without_overriding_explicit_url() {
        let raw = r#"
proxies:
  - { name: "HK-01", type: ss, server: 1.1.1.1, port: 443 }
rules:
  - MATCH,DIRECT
"#;
        let settings = AppSettings {
            delay_test_url: "https://cp.cloudflare.com/generate_204".into(),
            ..AppSettings::default()
        };
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![
                Policy {
                    id: "pol-defaulturl1".into(),
                    name: "AutoDefault".into(),
                    enabled: true,
                    egress: Egress::Filter {
                        include: vec!["HK".into()],
                        exclude: vec![],
                        custom_filter: None,
                        custom_exclude: None,
                    },
                    scheduler: Scheduler::UrlTest {
                        interval: 300,
                        tolerance: 100,
                        url: None,
                    },
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
                Policy {
                    id: "pol-expliciturl".into(),
                    name: "FallbackExplicit".into(),
                    enabled: true,
                    egress: Egress::Filter {
                        include: vec!["HK".into()],
                        exclude: vec![],
                        custom_filter: None,
                        custom_exclude: None,
                    },
                    scheduler: Scheduler::Fallback {
                        interval: 300,
                        url: Some("https://custom.example.com/probe".into()),
                    },
                    merged_groups: vec![],
                    matched_rules: vec![],
                    placements: vec![],
                },
            ],
            rules: vec![],
        };
        let merged =
            merge_config_yaml(raw_composed(Some(raw)).as_ref(), &settings, &overrides).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&merged).unwrap();
        let groups = parsed["proxy-groups"].as_sequence().unwrap();
        let auto_default = groups
            .iter()
            .find(|g| g["name"].as_str() == Some("AutoDefault"))
            .unwrap();
        let fallback_explicit = groups
            .iter()
            .find(|g| g["name"].as_str() == Some("FallbackExplicit"))
            .unwrap();
        assert_eq!(
            auto_default["url"].as_str(),
            Some("https://cp.cloudflare.com/generate_204")
        );
        assert_eq!(
            fallback_explicit["url"].as_str(),
            Some("https://custom.example.com/probe")
        );
    }

    #[test]
    fn bypass_entries_sit_between_doh_domain_blocks_and_port_guards() {
        let settings = AppSettings {
            tun_enabled: true,
            leak_protection_enabled: true,
            leak_protection_strict: true,
            bypass_entries: vec![BypassEntry::DomainSuffix("ts.net".into())],
            ..AppSettings::default()
        };
        let lines = injected_rule_lines(&settings);
        let doh_pos = lines
            .iter()
            .position(|l| l == "DOMAIN-SUFFIX,dns.google,REJECT")
            .unwrap();
        let bypass_pos = lines
            .iter()
            .position(|l| l == "DOMAIN-SUFFIX,ts.net,DIRECT")
            .unwrap();
        let quic_pos = lines
            .iter()
            .position(|l| l == "AND,((NETWORK,UDP),(DST-PORT,443)),REJECT")
            .unwrap();
        let stun_pos = lines
            .iter()
            .position(|l| l == "DST-PORT,3478,REJECT")
            .unwrap();
        assert!(doh_pos < bypass_pos);
        assert!(bypass_pos < quic_pos);
        assert!(bypass_pos < stun_pos);
    }
}
