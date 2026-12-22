//! Shared parser for the synthesized runtime configuration.
//!
//! The DNS preview, leak protection checks and the leak self-check all need to
//! know what the core will actually load. Parsing the same `runtime.yaml` with
//! one implementation keeps their verdicts consistent.

use crate::core::models::{is_encrypted_dns_server, parse_dns_nameservers, AppSettings};
use serde_yaml_ng::Value;
use std::fs;
use std::net::IpAddr;
use std::path::Path;

pub const DEFAULT_FAKE_IP_RANGE: &str = "198.18.0.1/16";
pub const DEFAULT_FAKE_IP_RANGE6: &str = "fc00::/18";

pub fn ip_in_cidr(ip: IpAddr, cidr: &str) -> bool {
    let Some((net_str, prefix_str)) = cidr.trim().split_once('/') else {
        return false;
    };
    let (Ok(net), Ok(prefix)) = (
        net_str.trim().parse::<IpAddr>(),
        prefix_str.trim().parse::<u8>(),
    ) else {
        return false;
    };
    match (ip, net) {
        (IpAddr::V4(ip_v4), IpAddr::V4(net_v4)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0u32
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(ip_v4) & mask) == (u32::from(net_v4) & mask)
        }
        (IpAddr::V6(ip_v6), IpAddr::V6(net_v6)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0u128
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(ip_v6) & mask) == (u128::from(net_v6) & mask)
        }
        _ => false,
    }
}

/// Encrypted upstreams used whenever TUN hardening overrides profile DNS.
pub const LEAK_SAFE_NAMESERVERS: [&str; 2] =
    ["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"];

pub const TUN_DNS_POLICY_PROFILE: &str = "profile";
pub const TUN_DNS_POLICY_LEAK_SAFE: &str = "leak_safe";
pub const TUN_DNS_POLICY_CUSTOM: &str = "custom";
/// Hard cap for custom encrypted upstreams in the synthesized runtime config.
pub const MAX_CUSTOM_DNS_SERVERS: usize = 8;

/// Effective TUN DNS policy derived from app settings.
///
/// Single source of truth shared by `config_engine::harden_tun_dns` (runtime
/// YAML synthesis) and `effective_config` (read-only preview) so the preview
/// can never drift from the DNS the core actually loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunDnsPolicyPlan {
    /// `profile`, `leak_safe`, or `custom` (may still fall back to leak-safe servers).
    pub policy: &'static str,
    /// Accepted encrypted custom upstreams, in order (at most `MAX_CUSTOM_DNS_SERVERS`).
    pub applied: Vec<String>,
    /// Custom entries dropped because they are not encrypted or exceed the cap.
    pub rejected: Vec<String>,
    /// `custom` was selected but every entry was rejected -> leak-safe upstreams apply.
    pub fallback: bool,
}

pub fn resolve_tun_dns_policy(settings: &AppSettings) -> TunDnsPolicyPlan {
    if !settings.tun_enabled {
        // Without TUN the profile's own DNS settings stay in effect.
        return TunDnsPolicyPlan {
            policy: TUN_DNS_POLICY_PROFILE,
            applied: Vec::new(),
            rejected: Vec::new(),
            fallback: false,
        };
    }
    if settings.leak_protection_enabled {
        return TunDnsPolicyPlan {
            policy: TUN_DNS_POLICY_LEAK_SAFE,
            applied: Vec::new(),
            rejected: Vec::new(),
            fallback: false,
        };
    }
    match settings.tun_dns_policy.as_str() {
        TUN_DNS_POLICY_PROFILE => TunDnsPolicyPlan {
            policy: TUN_DNS_POLICY_PROFILE,
            applied: Vec::new(),
            rejected: Vec::new(),
            fallback: false,
        },
        TUN_DNS_POLICY_CUSTOM => {
            let mut applied = Vec::new();
            let mut rejected = Vec::new();
            for entry in parse_dns_nameservers(&settings.tun_dns_nameservers) {
                if is_encrypted_dns_server(&entry) && applied.len() < MAX_CUSTOM_DNS_SERVERS {
                    applied.push(entry);
                } else {
                    rejected.push(entry);
                }
            }
            let fallback = applied.is_empty();
            TunDnsPolicyPlan {
                policy: TUN_DNS_POLICY_CUSTOM,
                applied,
                rejected,
                fallback,
            }
        }
        _ => TunDnsPolicyPlan {
            policy: TUN_DNS_POLICY_LEAK_SAFE,
            applied: Vec::new(),
            rejected: Vec::new(),
            fallback: false,
        },
    }
}

impl TunDnsPolicyPlan {
    /// Upstreams written into `dns.nameserver` under TUN hardening.
    /// Empty only for the `profile` policy, where profile DNS is kept untouched.
    pub fn hardened_nameservers(&self) -> Vec<String> {
        if self.policy == TUN_DNS_POLICY_PROFILE {
            return Vec::new();
        }
        if self.policy == TUN_DNS_POLICY_CUSTOM && !self.applied.is_empty() {
            return self.applied.clone();
        }
        LEAK_SAFE_NAMESERVERS
            .iter()
            .map(|server| (*server).to_string())
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RuntimeDnsConfig {
    /// False when the runtime YAML is missing or cannot be parsed.
    pub runtime_available: bool,
    pub tun_enable: bool,
    pub tun_stack: Option<String>,
    pub tun_strict_route: bool,
    pub tun_route_exclude_address: Vec<String>,
    pub tun_dns_mode: Option<String>,
    pub tun_dns_hijack: Vec<String>,
    pub dns_enable: bool,
    pub enhanced_mode: Option<String>,
    pub fake_ip_range: String,
    pub fake_ip_range6: String,
    pub respect_rules: bool,
    pub ipv6: bool,
    pub nameservers: Vec<String>,
    /// Upstreams from every `nameserver-policy` entry, flattened for validation.
    pub policy_nameservers: Vec<String>,
    pub rules: Vec<String>,
}

fn string_sequence(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_sequence)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl RuntimeDnsConfig {
    pub fn from_root(root: &Value) -> Self {
        let mut cfg = Self {
            runtime_available: true,
            fake_ip_range: DEFAULT_FAKE_IP_RANGE.to_string(),
            fake_ip_range6: DEFAULT_FAKE_IP_RANGE6.to_string(),
            ..Self::default()
        };

        if let Some(tun) = root.get(Value::from("tun")).and_then(Value::as_mapping) {
            cfg.tun_enable = tun
                .get(Value::from("enable"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            cfg.tun_stack = tun
                .get(Value::from("stack"))
                .and_then(Value::as_str)
                .map(str::to_string);
            cfg.tun_strict_route = tun
                .get(Value::from("strict-route"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            cfg.tun_route_exclude_address =
                string_sequence(tun.get(Value::from("route-exclude-address")));
            cfg.tun_dns_mode = tun
                .get(Value::from("dns-mode"))
                .and_then(Value::as_str)
                .map(str::to_string);
            cfg.tun_dns_hijack = string_sequence(tun.get(Value::from("dns-hijack")));
        }

        if let Some(dns) = root.get(Value::from("dns")).and_then(Value::as_mapping) {
            cfg.dns_enable = dns
                .get(Value::from("enable"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            cfg.enhanced_mode = dns
                .get(Value::from("enhanced-mode"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(range) = dns
                .get(Value::from("fake-ip-range"))
                .and_then(Value::as_str)
            {
                cfg.fake_ip_range = range.to_string();
            }
            if let Some(range6) = dns
                .get(Value::from("fake-ip-range6"))
                .and_then(Value::as_str)
            {
                cfg.fake_ip_range6 = range6.to_string();
            }
            cfg.respect_rules = dns
                .get(Value::from("respect-rules"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            cfg.ipv6 = dns
                .get(Value::from("ipv6"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            cfg.nameservers = string_sequence(dns.get(Value::from("nameserver")));
            cfg.policy_nameservers
                .extend(string_sequence(dns.get(Value::from("fallback"))));
            for policy_key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
                if let Some(policy) = dns.get(Value::from(policy_key)).and_then(Value::as_mapping) {
                    for value in policy.values() {
                        if let Some(server) = value.as_str() {
                            cfg.policy_nameservers.push(server.to_string());
                        } else if let Some(servers) = value.as_sequence() {
                            cfg.policy_nameservers.extend(
                                servers.iter().filter_map(Value::as_str).map(str::to_string),
                            );
                        }
                    }
                }
            }
        }

        cfg.rules = string_sequence(root.get(Value::from("rules")));
        cfg
    }

    pub fn parse(yaml: &str) -> Self {
        match serde_yaml_ng::from_str::<Value>(yaml) {
            Ok(root) => Self::from_root(&root),
            Err(_) => Self::default(),
        }
    }

    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .map(|yaml| Self::parse(&yaml))
            .unwrap_or_default()
    }

    pub fn hijacks_port_53(&self) -> bool {
        self.tun_dns_hijack.iter().any(|entry| entry == "any:53")
    }

    /// DNS guard check shared by leak protection status and self-check.
    pub fn has_safe_dns_guard(&self) -> bool {
        self.dns_enable
            && self.enhanced_mode.as_deref() == Some("fake-ip")
            && self.respect_rules
            && !self.nameservers.is_empty()
            && self
                .nameservers
                .iter()
                .chain(self.policy_nameservers.iter())
                .all(|server| is_encrypted_dns_server(server))
    }

    /// TUN guard check shared by leak protection status.
    pub fn has_safe_tun_guard(&self) -> bool {
        self.tun_enable && self.tun_dns_mode.as_deref() == Some("hijack") && self.hijacks_port_53()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tun_dns_and_rules_from_runtime_yaml() {
        let cfg = RuntimeDnsConfig::parse(
            r#"
tun:
  enable: true
  stack: mixed
  dns-mode: hijack
  dns-hijack:
    - any:53
dns:
  enable: true
  enhanced-mode: fake-ip
  respect-rules: true
  ipv6: true
  nameserver:
    - https://1.1.1.1/dns-query
rules:
  - MATCH,PROXY
"#,
        );
        assert!(cfg.runtime_available);
        assert!(cfg.has_safe_tun_guard());
        assert!(cfg.has_safe_dns_guard());
        assert_eq!(cfg.tun_stack.as_deref(), Some("mixed"));
        assert!(cfg.ipv6);
        assert_eq!(cfg.rules, vec!["MATCH,PROXY"]);
    }

    #[test]
    fn dns_guard_rejects_plaintext_nameserver_policy_upstreams() {
        let encrypted = RuntimeDnsConfig::parse(
            r#"
dns:
  enable: true
  enhanced-mode: fake-ip
  respect-rules: true
  nameserver:
    - https://1.1.1.1/dns-query
  nameserver-policy:
    "geosite:cn":
      - https://223.5.5.5/dns-query
      - https://1.12.12.12/dns-query
"#,
        );
        assert_eq!(
            encrypted.policy_nameservers,
            vec![
                "https://223.5.5.5/dns-query".to_string(),
                "https://1.12.12.12/dns-query".to_string()
            ]
        );
        assert!(encrypted.has_safe_dns_guard());

        let plaintext = RuntimeDnsConfig::parse(
            r#"
dns:
  enable: true
  enhanced-mode: fake-ip
  respect-rules: true
  nameserver:
    - https://1.1.1.1/dns-query
  nameserver-policy:
    "geosite:cn": 223.5.5.5
"#,
        );
        assert!(!plaintext.has_safe_dns_guard());
    }

    #[test]
    fn resolves_tun_dns_policy_modes() {
        let mut settings = AppSettings {
            tun_enabled: true,
            ..AppSettings::default()
        };
        assert_eq!(
            resolve_tun_dns_policy(&settings),
            TunDnsPolicyPlan {
                policy: TUN_DNS_POLICY_LEAK_SAFE,
                applied: Vec::new(),
                rejected: Vec::new(),
                fallback: false,
            }
        );

        settings.tun_dns_policy = TUN_DNS_POLICY_PROFILE.to_string();
        let profile = resolve_tun_dns_policy(&settings);
        assert_eq!(profile.policy, TUN_DNS_POLICY_PROFILE);
        assert!(profile.hardened_nameservers().is_empty());

        settings.tun_dns_policy = TUN_DNS_POLICY_CUSTOM.to_string();
        settings.tun_dns_nameservers =
            "https://1.1.1.1/dns-query, 223.5.5.5, tls://9.9.9.9".to_string();
        let custom = resolve_tun_dns_policy(&settings);
        assert_eq!(custom.policy, TUN_DNS_POLICY_CUSTOM);
        assert_eq!(
            custom.applied,
            vec!["https://1.1.1.1/dns-query", "tls://9.9.9.9"]
        );
        assert_eq!(custom.rejected, vec!["223.5.5.5"]);
        assert!(!custom.fallback);
        assert_eq!(custom.hardened_nameservers(), custom.applied);

        // Leak protection forces leak-safe upstreams even under custom policy.
        settings.leak_protection_enabled = true;
        let forced = resolve_tun_dns_policy(&settings);
        assert_eq!(forced.policy, TUN_DNS_POLICY_LEAK_SAFE);
        assert_eq!(
            forced.hardened_nameservers(),
            LEAK_SAFE_NAMESERVERS.to_vec()
        );
    }

    #[test]
    fn custom_policy_without_usable_entries_falls_back_to_leak_safe() {
        let settings = AppSettings {
            tun_enabled: true,
            tun_dns_policy: TUN_DNS_POLICY_CUSTOM.to_string(),
            tun_dns_nameservers: "223.5.5.5".to_string(),
            ..AppSettings::default()
        };
        let plan = resolve_tun_dns_policy(&settings);
        assert!(plan.applied.is_empty());
        assert_eq!(plan.rejected, vec!["223.5.5.5"]);
        assert!(plan.fallback);
        assert_eq!(plan.hardened_nameservers(), LEAK_SAFE_NAMESERVERS.to_vec());
    }

    #[test]
    fn invalid_or_missing_runtime_is_unavailable() {
        assert!(!RuntimeDnsConfig::parse("not: [valid").runtime_available);
        assert!(!RuntimeDnsConfig::default().runtime_available);
        assert!(!RuntimeDnsConfig::default().has_safe_dns_guard());
        assert!(!RuntimeDnsConfig::default().has_safe_tun_guard());
    }
}
