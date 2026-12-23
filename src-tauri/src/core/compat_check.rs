use crate::core::manager::CoreManager;
use crate::core::models::{AppSettings, BypassEntry, Issue, IssueSeverity, SystemHealth};
use crate::core::net_interfaces::is_virtual_interface_name;
use crate::platform::service;
use chrono::Utc;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceFact {
    pub name: String,
    pub ip: IpAddr,
    pub netmask: Option<IpAddr>,
    pub is_virtual: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatFacts {
    pub platform_tun_supported: bool,
    pub service_installed: bool,
    pub service_running: bool,
    pub service_compatible: bool,
    pub interfaces: Vec<InterfaceFact>,
    pub bypass_cidrs: Vec<String>,
    pub min_mtu: Option<u32>,
    pub tun_enabled: bool,
    pub system_proxy_desired: bool,
    pub system_proxy_observed: bool,
    pub core_running: bool,
    pub tun_fallback_reason: Option<String>,
}

fn parse_cidr(raw: &str) -> Option<(IpAddr, u8)> {
    let (addr, prefix) = raw.trim().split_once('/')?;
    let addr: IpAddr = addr.trim().parse().ok()?;
    let prefix: u8 = prefix.trim().parse().ok()?;
    match addr {
        IpAddr::V4(_) if prefix <= 32 => Some((addr, prefix)),
        IpAddr::V6(_) if prefix <= 128 => Some((addr, prefix)),
        _ => None,
    }
}

fn cidr_contains_ip(cidr: &str, ip: IpAddr) -> bool {
    let Some((network, prefix)) = parse_cidr(cidr) else {
        return false;
    };
    match (network, ip) {
        (IpAddr::V4(net), IpAddr::V4(ip)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(net) & mask) == (u32::from(ip) & mask)
        }
        (IpAddr::V6(net), IpAddr::V6(ip)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(net) & mask) == (u128::from(ip) & mask)
        }
        _ => false,
    }
}

pub fn bypass_cidrs(settings: &AppSettings) -> Vec<String> {
    let mut out = Vec::new();
    for entry in &settings.bypass_entries {
        if let BypassEntry::Cidr(cidr) = entry {
            out.push(cidr.trim().to_string());
        }
    }
    for token in settings.bypass_list.split([',', '\n', '\r', ';']) {
        let trimmed = token.trim();
        if parse_cidr(trimmed).is_some() {
            out.push(trimmed.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn subnet_covered(ip: Ipv4Addr, netmask: Option<Ipv4Addr>, bypass_cidrs: &[String]) -> bool {
    let prefix = netmask
        .map(|mask| u32::from(mask).count_ones() as u8)
        .unwrap_or(24)
        .min(32);
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    let network = Ipv4Addr::from(u32::from(ip) & mask);
    bypass_cidrs
        .iter()
        .any(|cidr| parse_cidr(cidr).is_some_and(|(net, _)| net == IpAddr::V4(network)))
        || bypass_cidrs
            .iter()
            .any(|cidr| cidr_contains_ip(cidr, IpAddr::V4(ip)))
}

pub fn evaluate_compat(facts: &CompatFacts, now: i64) -> Vec<Issue> {
    let mut issues = Vec::new();

    if !facts.platform_tun_supported {
        issues.push(
            Issue::new("compat.tun-service", IssueSeverity::Info, now)
                .with_param("state", "unsupported"),
        );
    } else if facts.tun_enabled && !facts.service_installed {
        issues.push(
            Issue::new("compat.tun-service", IssueSeverity::Fail, now)
                .with_param("state", "service-missing")
                .with_action("retryTun"),
        );
    } else if facts.tun_enabled && !facts.service_compatible {
        issues.push(
            Issue::new("compat.tun-service", IssueSeverity::Warn, now)
                .with_param("state", "service-outdated")
                .with_action("retryTun"),
        );
    } else if facts.service_installed && !facts.service_running {
        issues.push(
            Issue::new("compat.tun-service", IssueSeverity::Info, now)
                .with_param("state", "service-stopped"),
        );
    }

    let virtual_names: Vec<String> = facts
        .interfaces
        .iter()
        .filter(|iface| iface.is_virtual && !iface.ip.is_loopback())
        .filter(|iface| {
            let lower = iface.name.to_ascii_lowercase();
            !["utun", "tun", "awdl", "llw"]
                .iter()
                .any(|prefix| lower.starts_with(prefix))
        })
        .map(|iface| iface.name.clone())
        .collect();
    if !virtual_names.is_empty() {
        let mut names = virtual_names;
        names.sort();
        names.dedup();
        issues.push(
            Issue::new("compat.virtual-adapters", IssueSeverity::Warn, now)
                .with_param("interfaces", names.join(", "))
                .with_action("openNetworkSettings"),
        );
    }

    let mut uncovered = Vec::new();
    for iface in &facts.interfaces {
        if iface.is_virtual || iface.ip.is_loopback() {
            continue;
        }
        if let IpAddr::V4(ip) = iface.ip {
            if !ip.is_private() {
                continue;
            }
            let netmask = match iface.netmask {
                Some(IpAddr::V4(mask)) => Some(mask),
                _ => None,
            };
            if !subnet_covered(ip, netmask, &facts.bypass_cidrs) {
                uncovered.push(format!("{} ({})", iface.name, ip));
            }
        }
    }
    if !uncovered.is_empty() {
        issues.push(
            Issue::new("compat.lan-bypass", IssueSeverity::Warn, now)
                .with_param("interfaces", uncovered.join(", "))
                .with_action("openBypassSettings"),
        );
    }

    if let Some(mtu) = facts.min_mtu {
        if mtu < 1500 {
            issues.push(
                Issue::new("compat.mtu", IssueSeverity::Warn, now)
                    .with_param("mtu", mtu.to_string())
                    .with_action("openNetworkSettings"),
            );
        }
    }

    if facts.system_proxy_desired && !facts.system_proxy_observed {
        issues.push(
            Issue::new("compat.proxy-state", IssueSeverity::Warn, now)
                .with_param("state", "desired-on-observed-off")
                .with_action("enableSystemProxy"),
        );
    } else if !facts.system_proxy_desired && facts.system_proxy_observed {
        issues.push(
            Issue::new("compat.proxy-state", IssueSeverity::Info, now)
                .with_param("state", "desired-off-observed-on")
                .with_action("disableSystemProxy"),
        );
    }

    if let Some(reason) = &facts.tun_fallback_reason {
        issues.push(
            Issue::new("tun.fallback", IssueSeverity::Warn, now)
                .with_param("reason", reason.clone())
                .with_action("retryTun")
                .with_action("enableSystemProxy")
                .with_action("openCompat"),
        );
    }

    issues
}

pub fn interfaces_from_addrs(addrs: Vec<if_addrs::Interface>) -> Vec<InterfaceFact> {
    let mut out: Vec<InterfaceFact> = addrs
        .into_iter()
        .filter(|iface| !iface.is_loopback())
        .map(|iface| {
            let netmask = match &iface.addr {
                if_addrs::IfAddr::V4(v4) => Some(IpAddr::V4(v4.netmask)),
                if_addrs::IfAddr::V6(v6) => Some(IpAddr::V6(v6.netmask)),
            };
            let ip = iface.addr.ip();
            let name = iface.name;
            InterfaceFact {
                is_virtual: is_virtual_interface_name(&name),
                name,
                ip,
                netmask,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.ip.cmp(&b.ip)));
    out
}

#[cfg(any(target_os = "macos", test))]
pub fn parse_ifconfig_mtu(text: &str) -> Option<u32> {
    let mut current_iface: Option<String> = None;
    let mut min: Option<u32> = None;
    for line in text.lines() {
        let is_header = !line.starts_with('\t') && !line.starts_with(' ');
        if is_header {
            let name = line
                .split(':')
                .next()
                .unwrap_or_default()
                .trim()
                .to_string();
            current_iface = (!name.is_empty()).then_some(name);
        }
        let Some(name) = current_iface.as_deref() else {
            continue;
        };
        if is_virtual_interface_name(name) {
            continue;
        }
        if let Some(idx) = line.find("mtu ") {
            let rest = &line[idx + 4..];
            let token = rest.split_whitespace().next().unwrap_or_default();
            if let Ok(mtu) = token.parse::<u32>() {
                min = Some(min.map_or(mtu, |current| current.min(mtu)));
            }
        }
    }
    min
}

fn detect_min_mtu_uncached() -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let mut min: Option<u32> = None;
        let entries = std::fs::read_dir("/sys/class/net").ok()?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "lo" || is_virtual_interface_name(&name) {
                continue;
            }
            if let Ok(raw) = std::fs::read_to_string(entry.path().join("mtu")) {
                if let Ok(mtu) = raw.trim().parse::<u32>() {
                    min = Some(min.map_or(mtu, |current| current.min(mtu)));
                }
            }
        }
        return min;
    }
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("ifconfig").output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        return parse_ifconfig_mtu(&text);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

pub fn detect_min_mtu() -> Option<u32> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Option<u32>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((checked_at, value)) = *guard {
            if checked_at.elapsed() < Duration::from_secs(60) {
                return value;
            }
        }
    }
    let value = detect_min_mtu_uncached();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), value));
    }
    value
}

pub async fn collect_facts(core: &CoreManager) -> CompatFacts {
    let settings = core.settings.lock().await.clone();
    let status = core.status().await;
    let (service_installed, service_running, service_compatible) =
        tokio::task::spawn_blocking(|| {
            if !service::is_supported() {
                return (false, false, false);
            }
            let installed = service::is_service_installed();
            let (available, core_running, version) = service::probe();
            let compatible = service::protocol_compatible(available, version.as_deref());
            (installed, core_running, compatible)
        })
        .await
        .unwrap_or((false, false, false));
    let (interfaces, min_mtu) = tokio::task::spawn_blocking(|| {
        let interfaces = if_addrs::get_if_addrs()
            .map(interfaces_from_addrs)
            .unwrap_or_default();
        (interfaces, detect_min_mtu())
    })
    .await
    .unwrap_or((Vec::new(), None));
    CompatFacts {
        platform_tun_supported: service::is_supported(),
        service_installed,
        service_running,
        service_compatible,
        interfaces,
        bypass_cidrs: bypass_cidrs(&settings),
        min_mtu,
        tun_enabled: settings.tun_enabled,
        system_proxy_desired: settings.system_proxy,
        system_proxy_observed: status.system_proxy,
        core_running: status.core_running,
        tun_fallback_reason: core.tun_fallback_reason().await,
    }
}

pub async fn run_compat_check(core: &CoreManager) -> SystemHealth {
    let now = Utc::now().timestamp_millis();
    let facts = collect_facts(core).await;
    let mut issues = evaluate_compat(&facts, now);
    issues.extend(core.runtime_issues(now).await);
    SystemHealth {
        checked_at: now,
        safe_mode: core.is_safe_mode().await,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_facts() -> CompatFacts {
        CompatFacts {
            platform_tun_supported: true,
            service_installed: true,
            service_running: true,
            service_compatible: true,
            interfaces: Vec::new(),
            bypass_cidrs: vec!["192.168.0.0/16".to_string()],
            min_mtu: Some(1500),
            tun_enabled: false,
            system_proxy_desired: false,
            system_proxy_observed: false,
            core_running: true,
            tun_fallback_reason: None,
        }
    }

    #[test]
    fn windows_like_platform_reports_tun_unsupported_as_info() {
        let mut facts = base_facts();
        facts.platform_tun_supported = false;
        facts.service_installed = false;
        let issues = evaluate_compat(&facts, 10);
        let tun = issues
            .iter()
            .find(|issue| issue.id == "compat.tun-service")
            .unwrap();
        assert_eq!(tun.severity, IssueSeverity::Info);
        assert_eq!(
            tun.params.get("state").map(String::as_str),
            Some("unsupported")
        );
    }

    #[test]
    fn detects_uncovered_lan_subnet_and_virtual_adapters() {
        let mut facts = base_facts();
        facts.interfaces = vec![
            InterfaceFact {
                name: "en0".to_string(),
                ip: IpAddr::V4(Ipv4Addr::new(10, 0, 1, 5)),
                netmask: Some(IpAddr::V4(Ipv4Addr::new(255, 255, 255, 0))),
                is_virtual: false,
            },
            InterfaceFact {
                name: "tailscale0".to_string(),
                ip: IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2)),
                netmask: None,
                is_virtual: true,
            },
        ];
        let issues = evaluate_compat(&facts, 10);
        assert!(issues
            .iter()
            .any(|issue| issue.id == "compat.virtual-adapters"));
        let lan = issues
            .iter()
            .find(|issue| issue.id == "compat.lan-bypass")
            .unwrap();
        assert_eq!(lan.severity, IssueSeverity::Warn);
        assert!(lan
            .params
            .get("interfaces")
            .is_some_and(|value| value.contains("en0")));
    }

    #[test]
    fn covered_lan_subnet_is_not_flagged() {
        let mut facts = base_facts();
        facts.interfaces = vec![InterfaceFact {
            name: "en0".to_string(),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)),
            netmask: Some(IpAddr::V4(Ipv4Addr::new(255, 255, 255, 0))),
            is_virtual: false,
        }];
        let issues = evaluate_compat(&facts, 10);
        assert!(!issues.iter().any(|issue| issue.id == "compat.lan-bypass"));
    }

    #[test]
    fn proxy_mismatch_and_tun_fallback_produce_actionable_issues() {
        let mut facts = base_facts();
        facts.system_proxy_desired = true;
        facts.system_proxy_observed = false;
        facts.tun_fallback_reason = Some("service-unavailable".to_string());
        facts.min_mtu = Some(1400);
        let issues = evaluate_compat(&facts, 10);
        let proxy = issues
            .iter()
            .find(|issue| issue.id == "compat.proxy-state")
            .unwrap();
        assert!(proxy
            .actions
            .iter()
            .any(|action| action == "enableSystemProxy"));
        let fallback = issues
            .iter()
            .find(|issue| issue.id == "tun.fallback")
            .unwrap();
        assert!(fallback.actions.iter().any(|action| action == "retryTun"));
        assert!(issues.iter().any(|issue| issue.id == "compat.mtu"));
    }

    #[test]
    fn ifconfig_mtu_parser_ignores_virtual_interfaces() {
        let text = "lo0: flags=8049<UP,LOOPBACK> mtu 16384\n\tinet 127.0.0.1\nutun3: flags=8051<UP> mtu 1280\n\tinet 10.0.0.2\nen0: flags=8863<UP> mtu 1500\n\tinet 192.168.1.5 netmask 0xffffff00\n";
        assert_eq!(parse_ifconfig_mtu(text), Some(1500));
        let low = "en0: flags=8863<UP> mtu 1400\n\tinet 192.168.1.5 netmask 0xffffff00\n";
        assert_eq!(parse_ifconfig_mtu(low), Some(1400));
    }

    #[test]
    fn cidr_matching_handles_v4_and_v6() {
        assert!(cidr_contains_ip(
            "192.168.0.0/16",
            IpAddr::V4(Ipv4Addr::new(192, 168, 5, 1))
        ));
        assert!(!cidr_contains_ip(
            "192.168.0.0/16",
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))
        ));
        let v6 = "fd7a:115c:a1e0::1".parse::<std::net::Ipv6Addr>().unwrap();
        assert!(cidr_contains_ip("fd7a:115c:a1e0::/48", IpAddr::V6(v6)));
    }
}
