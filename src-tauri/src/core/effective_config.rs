//! Read-only view of the DNS configuration that will actually be loaded.
//!
//! The profile's own DNS settings, TUN hardening and UI toggles interact in
//! non-obvious ways. This module derives a small, safe preview from the same
//! synthesis function used for `runtime.yaml`; it never reads credentials or
//! returns proxy definitions.

use crate::core::composer::ComposeOutput;
use crate::core::config_engine::{
    build_rule_plan_from_composed, build_rule_plan_from_composed_with_sources, merge_config_yaml,
    merge_config_yaml_with_sources,
};
use crate::core::models::{AppSettings, BypassEntry, OverrideFileV2, RuleSource};
use crate::core::paths::AppPaths;
use crate::core::runtime_dns::{resolve_tun_dns_policy, RuntimeDnsConfig, TUN_DNS_POLICY_PROFILE};
use crate::core::sources::SourcesFile;
use crate::t;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveDnsConfig {
    /// `disabled`, `fake-ip`, or `redir-host`.
    pub mode: String,
    pub ipv6: bool,
    pub tun_hijack: bool,
    /// Effective TUN stack (e.g. `mixed`), when TUN is configured.
    pub tun_stack: Option<String>,
    /// Effective TUN DNS takeover mode (e.g. `hijack`), when set.
    pub tun_dns_mode: Option<String>,
    pub nameservers: Vec<String>,
    /// Effective DNS policy: `leak_safe`, `custom`, or `profile`.
    pub dns_policy: String,
    /// TUN currently replaces profile DNS with the leak-safe resolver.
    pub policy_overridden: bool,
    /// Validated custom upstreams applied under the `custom` policy.
    pub custom_applied: Vec<String>,
    /// Custom entries dropped because they are not encrypted DNS or exceed the 8-entry cap.
    pub custom_rejected: Vec<String>,
    /// `custom` policy is selected but every entry was rejected, so leak-safe upstreams are used.
    pub custom_fallback: bool,
    /// DNS-only YAML. Contains no proxy credentials or controller secret.
    pub dns_yaml: String,
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn preview(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
) -> Result<EffectiveDnsConfig, String> {
    preview_inner(composed, settings, overrides, None)
}

pub fn preview_with_sources(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    paths: &AppPaths,
) -> Result<EffectiveDnsConfig, String> {
    preview_inner(composed, settings, overrides, Some((sources, paths)))
}

fn preview_inner(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    remote: Option<(&SourcesFile, &AppPaths)>,
) -> Result<EffectiveDnsConfig, String> {
    let runtime = match remote {
        Some((sources, paths)) => {
            merge_config_yaml_with_sources(composed, settings, overrides, sources, paths)?
        }
        None => merge_config_yaml(composed, settings, overrides)?,
    };
    let root: Value = serde_yaml_ng::from_str(&runtime)
        .map_err(|e| t!("config.effective.parseEffectiveConfigFailed", e = e))?;
    let runtime_dns = RuntimeDnsConfig::from_root(&root);
    let dns = root.get(Value::from("dns")).and_then(Value::as_mapping);
    let mode = if runtime_dns.dns_enable {
        runtime_dns
            .enhanced_mode
            .as_deref()
            .unwrap_or("redir-host")
            .to_string()
    } else {
        "disabled".to_string()
    };
    let ipv6 = runtime_dns.ipv6;
    let nameservers = runtime_dns
        .nameservers
        .iter()
        .map(|server| redact_dns_server_str(server))
        .collect();
    let tun_hijack = runtime_dns.hijacks_port_53();
    let tun_stack = runtime_dns.tun_stack.clone();
    let tun_dns_mode = runtime_dns.tun_dns_mode.clone();
    let dns_yaml = match dns {
        Some(mapping) => {
            let mut redacted = mapping.clone();
            for key in [
                "nameserver",
                "fallback",
                "proxy-server-nameserver",
                "default-nameserver",
            ] {
                if let Some(value) = redacted.get_mut(Value::from(key)) {
                    redact_dns_server_value(value);
                }
            }
            for policy_key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
                if let Some(Value::Mapping(policies)) = redacted.get_mut(Value::from(policy_key)) {
                    for (_, value) in policies.iter_mut() {
                        redact_dns_server_value(value);
                    }
                }
            }
            serde_yaml_ng::to_string(&Value::Mapping(redacted))
                .map_err(|e| t!("config.effective.serializeDnsPreviewFailed", e = e))?
        }
        None => String::new(),
    };

    // Same resolver `harden_tun_dns` uses to synthesize `runtime.yaml`, so the
    // preview cannot drift from the DNS policy the core actually loads.
    let plan = resolve_tun_dns_policy(settings);
    let dns_policy = plan.policy.to_string();
    let policy_overridden = settings.tun_enabled && plan.policy != TUN_DNS_POLICY_PROFILE;
    let custom_applied = plan
        .applied
        .iter()
        .map(|entry| redact_dns_server_str(entry))
        .collect();
    let custom_rejected = plan
        .rejected
        .iter()
        .map(|entry| redact_dns_server_str(entry))
        .collect();

    Ok(EffectiveDnsConfig {
        mode,
        ipv6,
        tun_hijack,
        tun_stack,
        tun_dns_mode,
        nameservers,
        dns_policy,
        policy_overridden,
        custom_applied,
        custom_rejected,
        custom_fallback: plan.fallback,
        dns_yaml,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveConfigField {
    pub key: String,
    pub effective: String,
    pub profile: Option<String>,
    /// `app_setting`, `profile`, `leak_protection`, or `custom_override`.
    pub source: String,
    pub overridden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveTunConfig {
    pub enabled: bool,
    pub stack: Option<String>,
    pub auto_route: bool,
    pub auto_detect_interface: bool,
    pub strict_route: bool,
    pub route_exclude_address: Vec<String>,
    pub dns_mode: Option<String>,
    pub dns_hijack: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveRuleSummary {
    pub custom: usize,
    pub remote: usize,
    pub profile: usize,
    pub implicit: usize,
    /// App-injected guard rules (split-DNS direct routes and leak protection)
    /// injected ahead of custom and profile rules.
    pub guard: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveOverrideSummary {
    pub custom_groups: Vec<String>,
    pub custom_rules: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveConfigPreview {
    pub fields: Vec<EffectiveConfigField>,
    pub tun: EffectiveTunConfig,
    pub dns: EffectiveDnsConfig,
    pub rules: EffectiveRuleSummary,
    pub overrides: EffectiveOverrideSummary,
    pub redacted_yaml: String,
}

fn get_path<'a>(root: Option<&'a Value>, path: &[&str]) -> Option<&'a Value> {
    let mut current = root?;
    for key in path {
        current = current.as_mapping()?.get(Value::from(*key))?;
    }
    Some(current)
}

fn display_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "—".to_string(),
        Some(Value::Bool(v)) => v.to_string(),
        Some(Value::Number(v)) => v.to_string(),
        Some(Value::String(v)) => v.clone(),
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|item| display_value(Some(item)))
            .collect::<Vec<_>>()
            .join(", "),
        Some(other) => serde_yaml_ng::to_string(other)
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}

fn display_redacted_dns(value: Option<&Value>) -> String {
    let mut cloned = value.cloned().unwrap_or(Value::Null);
    redact_dns_server_value(&mut cloned);
    display_value(Some(&cloned))
}

fn is_standard_doh_path(path: &str) -> bool {
    matches!(path, "/dns-query" | "/resolve")
}

/// Redact credentials and non-standard URL paths while keeping common DoH
/// endpoints readable, e.g. `https://1.1.1.1/dns-query`.
fn redact_dns_server_str(text: &str) -> String {
    let Ok(url) = url::Url::parse(text) else {
        // Malformed URLs can still carry credentials or tokens; only keep
        // plaintext resolvers (e.g. `223.5.5.5`) readable.
        if text.contains(['@', '?', '#']) {
            return "***".to_string();
        }
        return text.to_string();
    };
    let Some(host) = url.host_str() else {
        return text.to_string();
    };
    let host = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    let authority = if url.username().is_empty() && url.password().is_none() {
        host
    } else {
        format!("***@{host}")
    };
    let mut redacted = format!("{}://{authority}", url.scheme());
    let path = url.path();
    if !path.is_empty() && path != "/" {
        if is_standard_doh_path(path) {
            redacted.push_str(path);
        } else {
            redacted.push_str("/***");
        }
    }
    if url.query().is_some() {
        redacted.push_str("?***");
    }
    redacted
}

fn redact_dns_server_value(value: &mut Value) {
    match value {
        Value::String(text) => {
            *text = redact_dns_server_str(text);
        }
        Value::Sequence(items) => {
            for item in items {
                redact_dns_server_value(item);
            }
        }
        Value::Mapping(map) => {
            for entry in map.values_mut() {
                redact_dns_server_value(entry);
            }
        }
        _ => {}
    }
}

fn is_sensitive_config_key(key_lower: &str) -> bool {
    if [
        "password",
        "secret",
        "token",
        "auth",
        "private-key",
        "pre-shared-key",
        "uuid",
        "credential",
        "header",
        "psk",
        "url",
    ]
    .iter()
    .any(|needle| key_lower.contains(needle))
    {
        return true;
    }
    // Covers `key`, `public-key`, `X-API-Key`, `api_key`, ...
    key_lower == "key" || key_lower.ends_with("-key") || key_lower.ends_with("_key")
}

/// Replace a proxy/rule provider with a small whitelist summary. Inline
/// payloads, headers, override values and subscription URLs can all carry
/// credentials or arbitrary remote content, so they are omitted rather than
/// copied into the preview. The URL presence is still shown as `***`.
fn summarize_provider(provider: &Value) -> Value {
    let mut summary = serde_yaml_ng::Mapping::new();
    if let Some(mapping) = provider.as_mapping() {
        for field in ["name", "type"] {
            if let Some(value) = mapping.get(Value::from(field)).and_then(Value::as_str) {
                summary.insert(Value::from(field), Value::from(value));
            }
        }
        if mapping.contains_key(Value::from("url")) {
            summary.insert(Value::from("url"), Value::from("***"));
        }
    }
    Value::Mapping(summary)
}

fn summarize_provider_maps(root: &mut Value) {
    let Some(map) = root.as_mapping_mut() else {
        return;
    };
    for key in ["proxy-providers", "rule-providers"] {
        if let Some(Value::Mapping(providers)) = map.get_mut(Value::from(key)) {
            for provider in providers.values_mut() {
                *provider = summarize_provider(provider);
            }
        }
    }
}

fn redact_value(value: &mut Value) {
    match value {
        Value::Mapping(map) => {
            for (key, entry) in map.iter_mut() {
                let key_lower = key.as_str().unwrap_or_default().to_ascii_lowercase();
                if is_sensitive_config_key(&key_lower) {
                    *entry = Value::from("***");
                } else if key_lower.contains("nameserver") || key_lower == "fallback" {
                    redact_dns_server_value(entry);
                } else {
                    redact_value(entry);
                }
            }
        }
        Value::Sequence(items) => {
            for item in items {
                redact_value(item);
            }
        }
        _ => {}
    }
}

fn build_redacted_yaml(root: &Value) -> String {
    let mut redacted = root.clone();
    if let Some(map) = redacted.as_mapping_mut() {
        map.insert(Value::from("secret"), Value::from("***"));
        if let Some(proxies) = map.get(Value::from("proxies")).and_then(Value::as_sequence) {
            let summary: Vec<Value> = proxies
                .iter()
                .filter_map(|proxy| {
                    let mapping = proxy.as_mapping()?;
                    let mut entry = serde_yaml_ng::Mapping::new();
                    if let Some(name) = mapping.get(Value::from("name")) {
                        entry.insert(Value::from("name"), name.clone());
                    }
                    if let Some(kind) = mapping.get(Value::from("type")) {
                        entry.insert(Value::from("type"), kind.clone());
                    }
                    Some(Value::Mapping(entry))
                })
                .collect();
            map.insert(Value::from("proxies"), Value::Sequence(summary));
        }
    }
    summarize_provider_maps(&mut redacted);
    redact_value(&mut redacted);
    serde_yaml_ng::to_string(&redacted).unwrap_or_default()
}

pub(crate) fn redact_profile_yaml(raw: &str) -> Result<String, String> {
    let root: Value =
        serde_yaml_ng::from_str(raw).map_err(|e| t!("core.profile.invalidYaml", e = e))?;
    Ok(build_redacted_yaml(&root))
}

/// Full read-only view of the synthesized configuration, with a per-field diff
/// against the raw profile and credential redaction.
#[cfg_attr(not(test), allow(dead_code))]
pub fn preview_full(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
) -> Result<EffectiveConfigPreview, String> {
    preview_full_inner(composed, settings, overrides, None)
}

pub fn preview_full_with_sources(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    paths: &AppPaths,
) -> Result<EffectiveConfigPreview, String> {
    preview_full_inner(composed, settings, overrides, Some((sources, paths)))
}

fn preview_full_inner(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    remote: Option<(&SourcesFile, &AppPaths)>,
) -> Result<EffectiveConfigPreview, String> {
    let runtime = match remote {
        Some((sources, paths)) => {
            merge_config_yaml_with_sources(composed, settings, overrides, sources, paths)?
        }
        None => merge_config_yaml(composed, settings, overrides)?,
    };
    let runtime_root: Value = serde_yaml_ng::from_str(&runtime)
        .map_err(|e| t!("config.effective.parseEffectiveConfigFailed", e = e))?;
    let profile_root: Option<Value> = composed
        .map(|output| output.yaml.as_str())
        .filter(|raw| !raw.trim().is_empty())
        .and_then(|raw| serde_yaml_ng::from_str::<Value>(raw).ok());

    let leak_tun = settings.leak_protection_enabled && settings.tun_enabled;
    let tun_source = if leak_tun {
        "leak_protection"
    } else if settings.tun_enabled {
        "app_setting"
    } else {
        "profile"
    };
    let tun_enable_source = if leak_tun {
        "leak_protection"
    } else {
        "app_setting"
    };
    let dns_target = resolve_tun_dns_policy(settings);
    let dns_source = if leak_tun {
        "leak_protection"
    } else if settings.tun_enabled && dns_target.policy != TUN_DNS_POLICY_PROFILE {
        "app_setting"
    } else {
        "profile"
    };

    let profile_or_builtin = |path: &[&str]| {
        if get_path(profile_root.as_ref(), path).is_some() {
            "profile"
        } else {
            "app_setting"
        }
    };
    let has_bypass_cidr = settings.tun_enabled
        && settings
            .bypass_entries
            .iter()
            .any(|entry| matches!(entry, BypassEntry::Cidr(_)));
    let has_bypass_domain = settings
        .bypass_entries
        .iter()
        .any(|entry| matches!(entry, BypassEntry::DomainSuffix(_)));
    let route_exclude_source = if has_bypass_cidr {
        "app_setting"
    } else {
        "profile"
    };
    let fake_ip_filter_source = if has_bypass_domain {
        "app_setting"
    } else {
        "profile"
    };

    let specs: Vec<(&str, Vec<&str>, &str, bool)> = vec![
        ("mixed-port", vec!["mixed-port"], "app_setting", false),
        ("allow-lan", vec!["allow-lan"], "app_setting", false),
        ("mode", vec!["mode"], "app_setting", false),
        ("ipv6", vec!["ipv6"], "app_setting", false),
        (
            "tcp-concurrent",
            vec!["tcp-concurrent"],
            profile_or_builtin(&["tcp-concurrent"]),
            false,
        ),
        (
            "unified-delay",
            vec!["unified-delay"],
            profile_or_builtin(&["unified-delay"]),
            false,
        ),
        (
            "profile.store-selected",
            vec!["profile", "store-selected"],
            profile_or_builtin(&["profile", "store-selected"]),
            false,
        ),
        (
            "profile.store-fake-ip",
            vec!["profile", "store-fake-ip"],
            profile_or_builtin(&["profile", "store-fake-ip"]),
            false,
        ),
        ("log-level", vec!["log-level"], "app_setting", false),
        (
            "find-process-mode",
            vec!["find-process-mode"],
            "app_setting",
            false,
        ),
        (
            "external-controller",
            vec!["external-controller"],
            "app_setting",
            false,
        ),
        ("secret", vec!["secret"], "app_setting", true),
        (
            "tun.enable",
            vec!["tun", "enable"],
            tun_enable_source,
            false,
        ),
        ("tun.stack", vec!["tun", "stack"], tun_source, false),
        (
            "tun.auto-route",
            vec!["tun", "auto-route"],
            tun_source,
            false,
        ),
        (
            "tun.auto-detect-interface",
            vec!["tun", "auto-detect-interface"],
            tun_source,
            false,
        ),
        (
            "tun.strict-route",
            vec!["tun", "strict-route"],
            tun_source,
            false,
        ),
        (
            "tun.route-exclude-address",
            vec!["tun", "route-exclude-address"],
            route_exclude_source,
            false,
        ),
        ("tun.dns-mode", vec!["tun", "dns-mode"], tun_source, false),
        (
            "tun.dns-hijack",
            vec!["tun", "dns-hijack"],
            tun_source,
            false,
        ),
        ("dns.enable", vec!["dns", "enable"], dns_source, false),
        (
            "dns.enhanced-mode",
            vec!["dns", "enhanced-mode"],
            dns_source,
            false,
        ),
        ("dns.ipv6", vec!["dns", "ipv6"], dns_source, false),
        (
            "dns.respect-rules",
            vec!["dns", "respect-rules"],
            dns_source,
            false,
        ),
        (
            "dns.nameserver",
            vec!["dns", "nameserver"],
            dns_source,
            false,
        ),
        (
            "dns.fake-ip-filter",
            vec!["dns", "fake-ip-filter"],
            fake_ip_filter_source,
            false,
        ),
    ];

    let mut fields = Vec::with_capacity(specs.len());
    for (key, path, source, secret) in specs {
        let effective_raw = get_path(Some(&runtime_root), &path);
        let profile_raw = get_path(profile_root.as_ref(), &path);
        let overridden = match (effective_raw, profile_raw) {
            (Some(effective), Some(profile)) => effective != profile,
            (Some(_), None) => false,
            _ => false,
        };
        let redact_dns = key == "dns.nameserver";
        let display_field = |value: Option<&Value>| {
            if secret && value.is_some() {
                "***".to_string()
            } else if redact_dns {
                display_redacted_dns(value)
            } else {
                display_value(value)
            }
        };
        let effective = display_field(effective_raw);
        let profile = profile_raw.map(|_| display_field(profile_raw));
        fields.push(EffectiveConfigField {
            key: key.to_string(),
            effective,
            profile,
            source: source.to_string(),
            overridden,
        });
    }

    let tun_map = runtime_root.get(Value::from("tun"));
    let tun = EffectiveTunConfig {
        enabled: get_path(Some(&runtime_root), &["tun", "enable"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        stack: get_path(Some(&runtime_root), &["tun", "stack"])
            .and_then(Value::as_str)
            .map(str::to_string),
        auto_route: get_path(Some(&runtime_root), &["tun", "auto-route"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        auto_detect_interface: get_path(Some(&runtime_root), &["tun", "auto-detect-interface"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        strict_route: get_path(Some(&runtime_root), &["tun", "strict-route"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        route_exclude_address: tun_map
            .and_then(|tun| tun.get(Value::from("route-exclude-address")))
            .and_then(Value::as_sequence)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        dns_mode: get_path(Some(&runtime_root), &["tun", "dns-mode"])
            .and_then(Value::as_str)
            .map(str::to_string),
        dns_hijack: tun_map
            .and_then(|tun| tun.get(Value::from("dns-hijack")))
            .and_then(Value::as_sequence)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    };

    let dns = preview_inner(composed, settings, overrides, remote)?;
    let planned = match remote {
        Some((sources, paths)) => build_rule_plan_from_composed_with_sources(
            composed, settings, overrides, sources, paths,
        )?,
        None => build_rule_plan_from_composed(composed, settings, overrides)?,
    };
    let rules = EffectiveRuleSummary {
        custom: planned
            .iter()
            .filter(|rule| rule.source == RuleSource::Custom)
            .count(),
        profile: planned
            .iter()
            .filter(|rule| rule.source == RuleSource::Profile)
            .count(),
        implicit: planned
            .iter()
            .filter(|rule| rule.source == RuleSource::Implicit)
            .count(),
        guard: planned
            .iter()
            .filter(|rule| rule.source == RuleSource::Guard)
            .count(),
        remote: planned
            .iter()
            .filter(|rule| rule.source == RuleSource::Remote)
            .count(),
        total: planned.len(),
    };
    let custom_groups = overrides
        .policies
        .iter()
        .filter(|policy| policy.enabled)
        .map(|policy| policy.name.clone())
        .collect::<Vec<_>>();
    let custom_rules = rules.custom;

    Ok(EffectiveConfigPreview {
        fields,
        tun,
        dns,
        rules,
        overrides: EffectiveOverrideSummary {
            custom_groups,
            custom_rules,
        },
        redacted_yaml: build_redacted_yaml(&runtime_root),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::composer::{compose_sources, ComposeOptions, SourceInput};
    use crate::core::models::CompositionSourceMode;

    fn raw_composed(raw: Option<&str>) -> Option<ComposeOutput> {
        let raw = raw
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(crate::core::config_engine::DEFAULT_BASE_YAML);
        Some(
            compose_sources(
                &[SourceInput {
                    profile_id: "p",
                    label: "P",
                    mode: CompositionSourceMode::Full,
                    raw_yaml: raw,
                    dialer_proxy: None,
                }],
                &ComposeOptions::default(),
            )
            .unwrap(),
        )
    }

    #[test]
    fn preview_reports_the_effective_tun_dns_without_proxy_credentials() {
        let settings = AppSettings {
            tun_enabled: true,
            ipv6: false,
            ..AppSettings::default()
        };
        let raw = "proxies: []\nrules:\n  - MATCH,DIRECT\ndns:\n  enable: true\n  enhanced-mode: redir-host\n  nameserver:\n    - 192.168.1.1\n";
        let preview = preview(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        assert_eq!(preview.mode, "fake-ip");
        assert!(!preview.ipv6);
        assert!(preview.tun_hijack);
        assert_eq!(preview.tun_stack.as_deref(), Some("mixed"));
        assert_eq!(preview.tun_dns_mode.as_deref(), Some("hijack"));
        assert_eq!(preview.dns_policy, "leak_safe");
        assert!(preview.policy_overridden);
        assert!(preview
            .nameservers
            .iter()
            .all(|s| s.starts_with("https://")));
        assert!(!preview.dns_yaml.contains("proxies"));
        assert!(!preview.dns_yaml.contains("controller"));
    }

    #[test]
    fn preview_reports_applied_and_rejected_custom_nameservers() {
        let mut settings = AppSettings {
            tun_enabled: true,
            tun_dns_policy: "custom".to_string(),
            tun_dns_nameservers: "https://1.1.1.1/dns-query, 223.5.5.5, tls://9.9.9.9".to_string(),
            ..AppSettings::default()
        };
        let configured = preview(
            raw_composed(Some("rules:\n  - MATCH,DIRECT\n")).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        assert_eq!(
            configured.custom_applied,
            vec!["https://1.1.1.1/dns-query", "tls://9.9.9.9"]
        );
        assert_eq!(configured.custom_rejected, vec!["223.5.5.5"]);
        assert!(!configured.custom_fallback);

        settings.tun_dns_nameservers = "223.5.5.5".to_string();
        let fallback = preview(
            raw_composed(Some("rules:\n  - MATCH,DIRECT\n")).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        assert!(fallback.custom_fallback);
        assert_eq!(fallback.custom_rejected, vec!["223.5.5.5"]);
        assert!(fallback.custom_applied.is_empty());
        assert!(fallback
            .nameservers
            .iter()
            .all(|server| server.starts_with("https://")));
    }

    #[test]
    fn preview_caps_applied_custom_nameservers_and_rejects_the_overflow() {
        let servers: Vec<String> = (1..=10)
            .map(|index| format!("https://dns{index}.example.com/dns-query"))
            .collect();
        let settings = AppSettings {
            tun_enabled: true,
            tun_dns_policy: "custom".to_string(),
            tun_dns_nameservers: servers.join(", "),
            ..AppSettings::default()
        };
        let configured = preview(None, &settings, &OverrideFileV2::default()).unwrap();
        assert_eq!(configured.custom_applied.len(), 8);
        assert_eq!(
            configured.custom_rejected,
            vec![
                "https://dns9.example.com/dns-query",
                "https://dns10.example.com/dns-query"
            ]
        );
        assert!(!configured.custom_fallback);
    }

    #[test]
    fn malformed_urls_with_credentials_are_fully_redacted() {
        assert_eq!(redact_dns_server_str("https://user:pass@"), "***");
        assert_eq!(
            redact_dns_server_str("https://dns.example.com?token=abc"),
            "https://dns.example.com?***"
        );
        assert_eq!(redact_dns_server_str("223.5.5.5"), "223.5.5.5");
    }

    #[test]
    fn preview_keeps_standard_doh_paths_but_redacts_credentials() {
        let settings = AppSettings {
            tun_enabled: true,
            tun_dns_policy: "custom".to_string(),
            tun_dns_nameservers: "https://user:pass@dns.example.com/dns-query?token=abc"
                .to_string(),
            ..AppSettings::default()
        };
        let configured = preview(None, &settings, &OverrideFileV2::default()).unwrap();
        assert_eq!(
            configured.custom_applied,
            vec!["https://***@dns.example.com/dns-query?***"]
        );
        assert!(!configured.dns_yaml.contains("user:pass"));
        assert!(!configured.dns_yaml.contains("token=abc"));
    }

    #[test]
    fn full_preview_reports_overrides_and_redacts_credentials() {
        let settings = AppSettings {
            tun_enabled: true,
            controller_secret: "app-secret".to_string(),
            ..AppSettings::default()
        };
        let raw = r#"
secret: profile-secret
mixed-port: 1080
tun:
  enable: false
  stack: gvisor
dns:
  enable: true
  enhanced-mode: redir-host
  nameserver:
    - https://dns.example.com/secret-token/dns-query
proxies:
  - { name: US-01, type: ss, server: 1.1.1.1, port: 443, password: proxy-pass }
rules:
  - DOMAIN-SUFFIX,example.com,DIRECT
  - MATCH,DIRECT
"#;
        let preview = preview_full(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let stack = preview
            .fields
            .iter()
            .find(|field| field.key == "tun.stack")
            .unwrap();
        assert_eq!(stack.effective, "mixed");
        assert_eq!(stack.profile.as_deref(), Some("gvisor"));
        assert!(stack.overridden);
        let secret = preview
            .fields
            .iter()
            .find(|field| field.key == "secret")
            .unwrap();
        assert_eq!(secret.effective, "***");
        assert!(!preview.redacted_yaml.contains("app-secret"));
        assert!(!preview.redacted_yaml.contains("profile-secret"));
        assert!(!preview.redacted_yaml.contains("proxy-pass"));
        assert!(!preview.redacted_yaml.contains("secret-token"));
        assert!(preview.redacted_yaml.contains("US-01"));
        assert!(!preview.dns.dns_yaml.contains("secret-token"));
        assert!(preview
            .dns
            .nameservers
            .iter()
            .all(|server| !server.contains("secret-token")));
        let nameserver_field = preview
            .fields
            .iter()
            .find(|field| field.key == "dns.nameserver")
            .unwrap();
        assert!(!nameserver_field.effective.contains("secret-token"));
        assert!(!nameserver_field
            .profile
            .as_deref()
            .unwrap_or_default()
            .contains("secret-token"));
        let tun_enable = preview
            .fields
            .iter()
            .find(|field| field.key == "tun.enable")
            .unwrap();
        assert_eq!(tun_enable.source, "app_setting");
        // Two split-DNS direct routes + two profile rules.
        assert_eq!(preview.rules.total, 4);
        assert_eq!(preview.tun.stack.as_deref(), Some("mixed"));
    }

    #[test]
    fn full_preview_redacts_provider_payloads_headers_and_protocol_keys() {
        let raw = r#"
proxy-providers:
  inline:
    type: http
    url: https://example.com/sub?token=provider-token
    path: ./inline.yaml
    headers:
      X-API-Key: header-secret
      Authorization: Bearer header-authorization
    payload:
      - { name: InlineNode, type: ss, server: 192.0.2.1, port: 443, password: inline-payload-secret }
rule-providers:
  ruleset:
    type: http
    behavior: domain
    format: yaml
    url: https://example.com/rules?token=rule-token
    headers:
      X-API-Key: rule-header-secret
    payload:
      - "DOMAIN,inline-payload.example,PROXY"
proxies:
  - { name: "WG-01", type: wireguard, server: 192.0.2.2, port: 51820, private-key: wg-private-key, public-key: wg-public-key, pre-shared-key: wg-pre-shared, psk: wg-psk, obfs-password: wg-obfs-password, client-secret: wg-client-secret, auth: wg-auth }
x-custom-protocol:
  obfs-password: top-level-obfs-password
  psk: top-level-psk
  client-secret: top-level-client-secret
  X-API-Key: top-level-api-key
rules:
  - MATCH,DIRECT
"#;
        let preview = preview_full(
            raw_composed(Some(raw)).as_ref(),
            &AppSettings::default(),
            &OverrideFileV2::default(),
        )
        .unwrap();
        let yaml = &preview.redacted_yaml;
        for secret in [
            "provider-token",
            "header-secret",
            "header-authorization",
            "inline-payload-secret",
            "InlineNode",
            "rule-token",
            "rule-header-secret",
            "inline-payload.example",
            "wg-private-key",
            "wg-public-key",
            "wg-pre-shared",
            "wg-psk",
            "wg-obfs-password",
            "wg-client-secret",
            "wg-auth",
            "top-level-obfs-password",
            "top-level-psk",
            "top-level-client-secret",
            "top-level-api-key",
        ] {
            assert!(
                !yaml.contains(secret),
                "redacted preview leaked {secret:?}:\n{yaml}"
            );
        }
        assert!(yaml.contains("WG-01"));
        assert!(yaml.contains("inline:"));
        assert!(yaml.contains("ruleset:"));
        assert!(yaml.contains("type: http"));
        assert!(yaml.contains("url: '***'"));
        // Still valid, parseable YAML after structural summarization.
        let _: Value = serde_yaml_ng::from_str(yaml).unwrap();
    }

    #[test]
    fn redacts_remote_profile_yaml_for_ipc_view() {
        let raw = r#"
proxies:
  - { name: HK, type: ss, server: 192.0.2.1, port: 443, password: super-secret, cipher: aes-128-gcm }
rules:
  - MATCH,DIRECT
"#;
        let redacted = redact_profile_yaml(raw).unwrap();
        assert!(redacted.contains("HK"));
        assert!(redacted.contains("MATCH,DIRECT"));
        assert!(!redacted.contains("super-secret"));
        assert!(!redacted.contains("192.0.2.1"));
    }

    #[test]
    fn preview_follows_profile_dns_when_tun_is_off() {
        let settings = AppSettings::default();
        let raw = "dns:\n  enable: true\n  enhanced-mode: redir-host\n  ipv6: true\n  nameserver:\n    - 192.168.1.1\n";
        let preview = preview(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        assert_eq!(preview.mode, "redir-host");
        assert!(preview.ipv6);
        assert!(!preview.tun_hijack);
        assert_eq!(preview.dns_policy, "profile");
        assert!(!preview.policy_overridden);
        assert_eq!(preview.nameservers, vec!["192.168.1.1"]);
    }

    #[test]
    fn full_preview_attributes_builtin_and_bypass_sources_accurately() {
        let settings = AppSettings {
            tun_enabled: true,
            bypass_entries: vec![BypassEntry::Cidr("100.64.0.0/10".into())],
            ..AppSettings::default()
        };
        let raw = r#"
tcp-concurrent: false
profile:
  store-selected: false
dns:
  enable: true
  fake-ip-filter:
    - "+.lan"
rules:
  - MATCH,DIRECT
"#;
        let preview = preview_full(
            raw_composed(Some(raw)).as_ref(),
            &settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let source_of = |key: &str| {
            preview
                .fields
                .iter()
                .find(|field| field.key == key)
                .map(|field| field.source.as_str())
        };
        assert_eq!(source_of("tcp-concurrent"), Some("profile"));
        assert_eq!(source_of("unified-delay"), Some("app_setting"));
        assert_eq!(source_of("profile.store-selected"), Some("profile"));
        assert_eq!(source_of("profile.store-fake-ip"), Some("app_setting"));
        assert_eq!(source_of("tun.route-exclude-address"), Some("app_setting"));
        assert_eq!(source_of("dns.fake-ip-filter"), Some("profile"));
    }
}
