use crate::core::manager::CoreManager;
use crate::core::models::{
    is_encrypted_dns_server, LeakCheckItem, LeakCheckReport, LeakCheckStatus,
};
use crate::core::runtime_dns::RuntimeDnsConfig;
use crate::t;
use chrono::Utc;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use uuid::Uuid;

const IPINFO_ENDPOINT: &str = "https://ipinfo.io";
const IPV4_ECHO_URL: &str = "https://ipv4.icanhazip.com";
const IPV6_ECHO_URL: &str = "https://ipv6.icanhazip.com";
const DNS_PROBE_ROUNDS: u8 = 3;

fn is_safe_dns_config(runtime: &RuntimeDnsConfig) -> bool {
    runtime.respect_rules
        && !runtime.nameservers.is_empty()
        && runtime
            .nameservers
            .iter()
            .all(|server| is_encrypted_dns_server(server))
}

fn ipv4_cidr_contains(cidr: &str, ip: Ipv4Addr) -> bool {
    let Some((network, prefix)) = cidr.trim().split_once('/') else {
        return false;
    };
    let Ok(network) = network.parse::<Ipv4Addr>() else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u32>() else {
        return false;
    };
    if prefix > 32 {
        return false;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    (u32::from(ip) & mask) == (u32::from(network) & mask)
}

fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        other => other,
    }
}

fn is_local_or_private_ip(ip: IpAddr) -> bool {
    match canonical_ip(ip) {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
        }
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_unexpected_public_ip(ip: IpAddr, fake_ip_range: &str) -> bool {
    match canonical_ip(ip) {
        IpAddr::V4(v4) => {
            !ipv4_cidr_contains(fake_ip_range, v4) && !is_local_or_private_ip(IpAddr::V4(v4))
        }
        IpAddr::V6(v6) => !is_local_or_private_ip(IpAddr::V6(v6)),
    }
}

fn asn_token(org: &str) -> Option<&str> {
    let token = org.split_whitespace().next()?;
    // Compare on bytes so a non-ASCII org name can never slice mid-codepoint.
    let bytes = token.as_bytes();
    if bytes.len() <= 2 || !bytes[..2].eq_ignore_ascii_case(b"AS") {
        return None;
    }
    // `bytes[..2]` matched ASCII, so byte index 2 is a valid char boundary.
    token[2..]
        .chars()
        .all(|c| c.is_ascii_digit())
        .then_some(token)
}

fn same_organization(a: &str, b: &str) -> bool {
    if a.trim().eq_ignore_ascii_case(b.trim()) {
        return true;
    }
    match (asn_token(a.trim()), asn_token(b.trim())) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        _ => false,
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct IpInfo {
    #[serde(default)]
    country: Option<String>,
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    org: Option<String>,
}

#[derive(Debug, Clone)]
struct ExitProbe {
    ip: String,
    info: Option<IpInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolverVerdict {
    TrustedDoh,
    ExitResolver,
    Local,
    CnLeak,
    Unexpected,
    Unknown,
}

fn is_trusted_doh_org(org: &str) -> bool {
    let lower = org.to_ascii_lowercase();
    lower.contains("cloudflare") || lower.contains("google")
}

fn judge_resolver(ip_text: &str, geo: Option<&IpInfo>, exit_org: Option<&str>) -> ResolverVerdict {
    let Ok(ip) = ip_text.parse::<IpAddr>() else {
        return ResolverVerdict::Unknown;
    };
    if is_local_or_private_ip(ip) {
        return ResolverVerdict::Local;
    }
    let Some(info) = geo else {
        return ResolverVerdict::Unknown;
    };
    let org = info.org.as_deref().unwrap_or("");
    if is_trusted_doh_org(org) {
        return ResolverVerdict::TrustedDoh;
    }
    if exit_org.is_some_and(|exit| same_organization(org, exit)) {
        return ResolverVerdict::ExitResolver;
    }
    if info
        .country
        .as_deref()
        .is_some_and(|country| country.eq_ignore_ascii_case("CN"))
    {
        return ResolverVerdict::CnLeak;
    }
    ResolverVerdict::Unexpected
}

fn build_check_item(id: &str, status: LeakCheckStatus, detail: Option<String>) -> LeakCheckItem {
    LeakCheckItem {
        id: id.to_string(),
        status,
        detail,
    }
}

fn build_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(concat!("Vanta-Desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| t!("core.leak.createCheckClientFailed", e = e))
}

async fn fetch_ipinfo(client: &reqwest::Client, ip: &str) -> Option<IpInfo> {
    let url = format!("{IPINFO_ENDPOINT}/{ip}/json");
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json::<IpInfo>().await.ok()
}

fn format_exit(probe: &ExitProbe) -> String {
    let mut parts = vec![probe.ip.clone()];
    if let Some(info) = &probe.info {
        let location = [info.country.as_deref(), info.region.as_deref()]
            .iter()
            .flatten()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !location.is_empty() {
            parts.push(location);
        }
        if let Some(org) = info.org.as_deref().filter(|s| !s.trim().is_empty()) {
            parts.push(org.to_string());
        }
    }
    parts.join(" · ")
}

fn format_resolver(ip: &str, geo: Option<&IpInfo>) -> String {
    match geo {
        Some(info) => {
            let location = [info.country.as_deref(), info.city.as_deref()]
                .iter()
                .flatten()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let tail = [location.as_str(), info.org.as_deref().unwrap_or("")]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ");
            if tail.is_empty() {
                ip.to_string()
            } else {
                format!("{ip} · {tail}")
            }
        }
        None => ip.to_string(),
    }
}

async fn probe_ipv4_exit(client: &reqwest::Client) -> Result<ExitProbe, String> {
    let response = client
        .get(IPV4_ECHO_URL)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| t!("core.leak.ipv4EgressRequestFailed", e = e))?;
    if !response.status().is_success() {
        return Err(t!(
            "core.leak.ipv4EgressHttpStatus",
            arg0 = response.status().as_u16()
        ));
    }
    let ip = response
        .text()
        .await
        .map_err(|e| t!("core.leak.readIPv4EgressResponseFailed", e = e))?
        .trim()
        .to_string();
    if ip.parse::<Ipv4Addr>().is_err() {
        return Err(t!("core.leak.invalidIPv4EgressResponse", ip = ip));
    }
    let info = fetch_ipinfo(client, &ip).await;
    Ok(ExitProbe { ip, info })
}

async fn probe_ipv6_exit(client: &reqwest::Client) -> Option<ExitProbe> {
    let response = client
        .get(IPV6_ECHO_URL)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let ip = response.text().await.ok()?.trim().to_string();
    if ip.parse::<Ipv6Addr>().is_err() {
        return None;
    }
    let info = fetch_ipinfo(client, &ip).await;
    Some(ExitProbe { ip, info })
}

async fn probe_ipleak_dns(client: &reqwest::Client) -> Result<Vec<String>, String> {
    let mut session = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    session.truncate(40);

    let mut resolvers: BTreeMap<String, u64> = BTreeMap::new();
    for step in 1..=DNS_PROBE_ROUNDS {
        let url = format!("https://{session}-{step}.ipleak.net/dnsdetection/");
        let response = client
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map_err(|e| t!("core.leak.dnsProbeRequestFailed", e = e))?;
        if !response.status().is_success() {
            return Err(t!(
                "core.leak.dnsProbeHttpStatus",
                arg0 = response.status().as_u16()
            ));
        }
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|e| t!("core.leak.dnsProbeParseFailed", e = e))?;
        if let Some(map) = body.get("ip").and_then(serde_json::Value::as_object) {
            for (ip, hits) in map {
                *resolvers.entry(ip.clone()).or_insert(0) += hits.as_u64().unwrap_or(1);
            }
        }
    }
    Ok(resolvers.into_keys().collect())
}

async fn evaluate_resolvers(
    client: &reqwest::Client,
    resolvers: &[String],
    exit_org: Option<&str>,
) -> (LeakCheckStatus, String) {
    let mut any_fail = false;
    let mut any_warn = false;
    let mut parts = Vec::new();

    for ip in resolvers.iter().take(10) {
        let is_local = ip
            .parse::<IpAddr>()
            .map(is_local_or_private_ip)
            .unwrap_or(true);
        let geo = if is_local {
            None
        } else {
            fetch_ipinfo(client, ip).await
        };
        let verdict = judge_resolver(ip, geo.as_ref(), exit_org);
        match verdict {
            ResolverVerdict::Local | ResolverVerdict::CnLeak => any_fail = true,
            ResolverVerdict::Unexpected | ResolverVerdict::Unknown => any_warn = true,
            ResolverVerdict::TrustedDoh | ResolverVerdict::ExitResolver => {}
        }
        parts.push(format_resolver(ip, geo.as_ref()));
    }

    let status = if any_fail {
        LeakCheckStatus::Fail
    } else if any_warn {
        LeakCheckStatus::Warn
    } else {
        LeakCheckStatus::Pass
    };
    (status, parts.join(&t!("core.leak.semicolonSeparator")))
}

async fn probe_system_fake_ip(fake_ip_range: &str) -> (LeakCheckStatus, Option<String>) {
    let suffix = Uuid::new_v4().simple().to_string();
    let probe_host = format!("leakcheck-{}.example.com", &suffix[..12]);

    let outcome = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((probe_host.as_str(), 443)),
    )
    .await;
    match outcome {
        Ok(Ok(addrs)) => {
            let ips: Vec<IpAddr> = addrs.map(|addr| canonical_ip(addr.ip())).collect();
            if ips.is_empty() {
                return (
                    LeakCheckStatus::Warn,
                    Some(t!("core.leak.systemResolveNoAddress")),
                );
            }
            let fake_ip = ips
                .iter()
                .find(|ip| matches!(ip, IpAddr::V4(v4) if ipv4_cidr_contains(fake_ip_range, *v4)));
            let has_unexpected_public = ips
                .iter()
                .any(|ip| is_unexpected_public_ip(*ip, fake_ip_range));
            if let Some(ip) = fake_ip.filter(|_| !has_unexpected_public) {
                return (LeakCheckStatus::Pass, Some(ip.to_string()));
            }
            let mut rendered: Vec<String> = ips.iter().map(ToString::to_string).collect();
            rendered.sort();
            rendered.dedup();
            (
                LeakCheckStatus::Fail,
                Some(t!(
                    "core.leak.systemDnsRealAddress",
                    arg0 = rendered.join(", ")
                )),
            )
        }
        Ok(Err(err)) => (
            LeakCheckStatus::Warn,
            Some(t!("core.leak.systemResolveFailed", err = err)),
        ),
        Err(_) => (
            LeakCheckStatus::Warn,
            Some(t!("core.leak.systemResolveTimeout")),
        ),
    }
}

/// Run the built-in leak self-check against the current runtime and network path.
///
/// Only user-triggered: this sends requests to ipleak.net, ipinfo.io and icanhazip.com.
pub async fn run_leak_check(core: &CoreManager) -> Result<LeakCheckReport, String> {
    let now = Utc::now().timestamp_millis();
    let settings = core.settings.lock().await.clone();
    let status = core.status().await;
    let runtime = RuntimeDnsConfig::load(&core.paths.runtime_yaml);

    let tun_ready = settings.tun_enabled
        && status.core_running
        && runtime.runtime_available
        && runtime.tun_enable;
    let mut items = vec![build_check_item(
        "tunMode",
        if tun_ready {
            LeakCheckStatus::Pass
        } else {
            LeakCheckStatus::Fail
        },
        if tun_ready {
            None
        } else {
            Some(
                if !status.core_running {
                    "core not running"
                } else if !settings.tun_enabled {
                    "tun disabled"
                } else if !runtime.runtime_available {
                    "runtime config missing"
                } else {
                    "runtime tun disabled"
                }
                .to_string(),
            )
        },
    )];

    if !tun_ready {
        let reason = if !status.core_running {
            "core not running"
        } else if !settings.tun_enabled {
            "tun disabled"
        } else if !runtime.runtime_available {
            "runtime config missing"
        } else {
            "runtime tun disabled"
        }
        .to_string();
        items.push(build_check_item(
            "systemDns",
            LeakCheckStatus::Fail,
            Some(reason.clone()),
        ));
        items.push(build_check_item(
            "upstreamDns",
            LeakCheckStatus::Fail,
            Some(reason),
        ));
        items.push(build_check_item("ipv4Exit", LeakCheckStatus::Info, None));
        items.push(build_check_item("ipv6Leak", LeakCheckStatus::Info, None));
        return Ok(LeakCheckReport {
            checked_at: now,
            tun_enabled: settings.tun_enabled,
            items,
        });
    }

    let dns_mode_ok = runtime.tun_dns_mode.as_deref() == Some("hijack")
        && runtime.enhanced_mode.as_deref() == Some("fake-ip");
    let system_dns = if dns_mode_ok {
        probe_system_fake_ip(&runtime.fake_ip_range).await
    } else {
        (
            LeakCheckStatus::Fail,
            Some(format!(
                "tun.dns-mode={}; dns.enhanced-mode={}",
                runtime.tun_dns_mode.as_deref().unwrap_or("-"),
                runtime.enhanced_mode.as_deref().unwrap_or("-")
            )),
        )
    };
    items.push(build_check_item("systemDns", system_dns.0, system_dns.1));

    let client = build_client(12)?;
    let (ipv4_res, ipv6_res, dns_res) = tokio::join!(
        probe_ipv4_exit(&client),
        probe_ipv6_exit(&client),
        probe_ipleak_dns(&client)
    );

    let exit_org: Option<String> = ipv4_res
        .as_ref()
        .ok()
        .and_then(|probe| probe.info.as_ref())
        .and_then(|info| info.org.clone());
    match dns_res {
        Ok(resolvers) if resolvers.is_empty() => {
            items.push(build_check_item(
                "upstreamDns",
                LeakCheckStatus::Warn,
                Some(t!("core.leak.noResolverIp")),
            ));
        }
        Ok(resolvers) => {
            let (mut dns_status, mut detail) =
                evaluate_resolvers(&client, &resolvers, exit_org.as_deref()).await;
            if !is_safe_dns_config(&runtime) {
                if dns_status == LeakCheckStatus::Pass {
                    dns_status = LeakCheckStatus::Warn;
                }
                detail.push_str(&t!("core.leak.dnsConfigNotHardened"));
            }
            items.push(build_check_item("upstreamDns", dns_status, Some(detail)));
        }
        Err(err) => {
            items.push(build_check_item(
                "upstreamDns",
                LeakCheckStatus::Warn,
                Some(err),
            ));
        }
    }

    match ipv4_res {
        Ok(probe) => items.push(build_check_item(
            "ipv4Exit",
            LeakCheckStatus::Pass,
            Some(format_exit(&probe)),
        )),
        Err(err) => items.push(build_check_item(
            "ipv4Exit",
            LeakCheckStatus::Warn,
            Some(err),
        )),
    }

    match ipv6_res {
        None => items.push(build_check_item("ipv6Leak", LeakCheckStatus::Pass, None)),
        Some(probe) => {
            let detail = format_exit(&probe);
            let v6_org = probe.info.as_ref().and_then(|info| info.org.as_deref());
            let status = match (v6_org, exit_org.as_deref()) {
                (Some(a), Some(b)) if same_organization(a, b) => LeakCheckStatus::Pass,
                (Some(_), Some(_)) => LeakCheckStatus::Fail,
                _ => LeakCheckStatus::Warn,
            };
            items.push(build_check_item("ipv6Leak", status, Some(detail)));
        }
    }

    Ok(LeakCheckReport {
        checked_at: now,
        tun_enabled: settings.tun_enabled,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asn_token_handles_non_ascii_and_non_asn_orgs() {
        assert_eq!(asn_token("AS13335 Cloudflare, Inc."), Some("AS13335"));
        assert_eq!(asn_token("中国移动通信集团"), None);
        assert_eq!(asn_token("ÅS12345 Example"), None);
        assert_eq!(asn_token("AS"), None);
        assert_eq!(asn_token("AS12x"), None);
    }

    #[test]
    fn cidr_matching_handles_mapped_hosts_and_ranges() {
        assert!(ipv4_cidr_contains(
            "198.18.0.1/16",
            Ipv4Addr::new(198, 18, 0, 28)
        ));
        assert!(ipv4_cidr_contains(
            "198.18.0.1/16",
            Ipv4Addr::new(198, 18, 255, 254)
        ));
        assert!(!ipv4_cidr_contains(
            "198.18.0.1/16",
            Ipv4Addr::new(198, 19, 0, 1)
        ));
        assert!(!ipv4_cidr_contains(
            "198.18.0.1/16",
            Ipv4Addr::new(1, 1, 1, 1)
        ));
        assert!(!ipv4_cidr_contains(
            "bad-cidr",
            Ipv4Addr::new(198, 18, 0, 1)
        ));
    }

    #[test]
    fn identifies_private_and_public_ips() {
        assert!(is_local_or_private_ip("192.168.5.1".parse().unwrap()));
        assert!(is_local_or_private_ip("10.0.0.8".parse().unwrap()));
        assert!(is_local_or_private_ip("::1".parse().unwrap()));
        assert!(is_local_or_private_ip("fd00::1".parse().unwrap()));
        assert!(!is_local_or_private_ip("223.5.5.5".parse().unwrap()));
        assert!(!is_local_or_private_ip("92.60.43.4".parse().unwrap()));
        assert!(is_unexpected_public_ip(
            "::ffff:103.102.166.224".parse().unwrap(),
            "198.18.0.1/16"
        ));
        assert!(!is_unexpected_public_ip(
            "::ffff:198.18.1.35".parse().unwrap(),
            "198.18.0.1/16"
        ));
    }

    #[test]
    fn judges_resolvers_against_expected_doh_and_exit_org() {
        let cloudflare = IpInfo {
            country: Some("US".into()),
            org: Some("AS13335 Cloudflare, Inc.".into()),
            ..Default::default()
        };
        assert_eq!(
            judge_resolver(
                "172.70.121.222",
                Some(&cloudflare),
                Some("AS3258 xTom Japan Corporation")
            ),
            ResolverVerdict::TrustedDoh
        );

        let exit_resolver = IpInfo {
            country: Some("JP".into()),
            org: Some("AS3258 xTom Japan Corporation".into()),
            ..Default::default()
        };
        assert_eq!(
            judge_resolver(
                "92.60.43.4",
                Some(&exit_resolver),
                Some("AS3258 xTom Japan Corporation")
            ),
            ResolverVerdict::ExitResolver
        );

        let cn_mobile = IpInfo {
            country: Some("CN".into()),
            org: Some("AS9808 China Mobile Communications Group Co., Ltd.".into()),
            ..Default::default()
        };
        assert_eq!(
            judge_resolver(
                "117.135.171.52",
                Some(&cn_mobile),
                Some("AS3258 xTom Japan Corporation")
            ),
            ResolverVerdict::CnLeak
        );

        let other = IpInfo {
            country: Some("US".into()),
            org: Some("AS16509 Amazon.com, Inc.".into()),
            ..Default::default()
        };
        assert_eq!(
            judge_resolver(
                "1.2.3.4",
                Some(&other),
                Some("AS3258 xTom Japan Corporation")
            ),
            ResolverVerdict::Unexpected
        );
        assert_eq!(
            judge_resolver("192.168.5.1", None, None),
            ResolverVerdict::Local
        );
        assert_eq!(
            judge_resolver("8.8.8.8", None, None),
            ResolverVerdict::Unknown
        );
    }

    #[test]
    fn parses_runtime_tun_and_dns_config() {
        let cfg = RuntimeDnsConfig::parse(
            r#"
tun:
  enable: true
  dns-mode: hijack
dns:
  enable: true
  enhanced-mode: fake-ip
  respect-rules: true
  fake-ip-range: 198.18.0.1/16
  nameserver:
    - https://1.1.1.1/dns-query
    - https://8.8.8.8/dns-query
"#,
        );
        assert!(cfg.runtime_available);
        assert!(cfg.tun_enable);
        assert_eq!(cfg.tun_dns_mode.as_deref(), Some("hijack"));
        assert_eq!(cfg.enhanced_mode.as_deref(), Some("fake-ip"));
        assert!(cfg.respect_rules);
        assert_eq!(cfg.fake_ip_range, "198.18.0.1/16");
        assert_eq!(cfg.nameservers.len(), 2);
        assert!(is_safe_dns_config(&cfg));
        assert!(!RuntimeDnsConfig::parse("not: [valid").runtime_available);
    }

    #[test]
    fn flags_plain_or_unrouted_nameservers_as_unsafe() {
        let cfg = RuntimeDnsConfig::parse(
            r#"
dns:
  nameserver:
    - 223.5.5.5
  respect-rules: false
"#,
        );
        assert!(cfg.runtime_available);
        assert!(!is_safe_dns_config(&cfg));
    }
}
