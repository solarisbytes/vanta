//! End-to-end target network diagnostics reusing existing DNS query, rule
//! matcher, and Mihomo native `/proxies/:name/delay?url=` probing.
//!
//! Policy-chain expansion intentionally lives only on the frontend
//! (`src/lib/proxyGroupGraph.ts::resolveEffectiveRoute`). Egress IP discovery
//! is a separate stage always routed through the local Mihomo mixed port; ASN
//! enrichment reads the local `ASN.mmdb` file with zero third-party lookups.

use crate::core::config_engine::build_rule_plan_from_composed;
use crate::core::controller;
use crate::core::geodata;
use crate::core::manager::CoreManager;
use crate::core::models::{
    DiagnosticConnectivityStage, DiagnosticDnsStage, DiagnosticEgressIpStage,
    NetworkDiagnosticsReport, ProxyGroupView,
};
use crate::core::rule_test;
use crate::t;
use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant};

const PROBE_TIMEOUT_MS: u64 = 5_000;
const EGRESS_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_EGRESS_BODY_BYTES: usize = 4 * 1024;
const PRIMARY_EGRESS_ENDPOINT: &str = "https://api.ipify.org?format=json";
const FALLBACK_EGRESS_ENDPOINT: &str = "https://ifconfig.me/ip";

/// Validated diagnostic target. `display_target` is safe to echo back over IPC
/// (credentials and fragments are stripped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedDiagnosticTarget {
    pub host: String,
    pub probe_url: String,
    pub is_ip: bool,
    pub display_target: String,
}

fn normalized_host_from_url(parsed: &url::Url) -> Result<String, String> {
    let Some(raw_host) = parsed.host_str() else {
        return Err(t!("core.diagnostics.invalidTarget"));
    };
    let host = raw_host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return Err(t!("core.diagnostics.invalidTarget"));
    }
    Ok(host)
}

/// Validate and normalize a domain, IP, or HTTP(S) URL for diagnostics.
/// Parsing uses `url::Url` so host/port/query handling stays consistent.
pub fn normalize_diagnostic_target(raw: &str) -> Result<NormalizedDiagnosticTarget, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 2048
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(t!("core.diagnostics.invalidTarget"));
    }

    if trimmed.contains("://") {
        let scheme = trimmed.split("://").next().unwrap_or_default();
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return Err(t!("core.diagnostics.invalidTarget"));
        }
        let mut parsed =
            url::Url::parse(trimmed).map_err(|_| t!("core.diagnostics.invalidTarget"))?;
        if parsed.port() == Some(0) {
            return Err(t!("core.diagnostics.invalidTarget"));
        }
        let host = normalized_host_from_url(&parsed)?;
        let is_ip = host.parse::<IpAddr>().is_ok();
        // Strip embedded credentials before echoing or forwarding probe URLs.
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_fragment(None);
        let sanitized = parsed.to_string();
        return Ok(NormalizedDiagnosticTarget {
            host,
            probe_url: sanitized.clone(),
            is_ip,
            display_target: sanitized,
        });
    }

    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        let host = ip.to_string().to_ascii_lowercase();
        let probe_url = match ip {
            IpAddr::V6(_) => format!("https://[{host}]"),
            IpAddr::V4(_) => format!("https://{host}"),
        };
        return Ok(NormalizedDiagnosticTarget {
            host,
            probe_url,
            is_ip: true,
            display_target: trimmed.to_string(),
        });
    }

    if trimmed.contains('@') {
        return Err(t!("core.diagnostics.invalidTarget"));
    }

    let mut parsed = url::Url::parse(&format!("https://{trimmed}"))
        .map_err(|_| t!("core.diagnostics.invalidTarget"))?;
    if parsed.port() == Some(0) {
        return Err(t!("core.diagnostics.invalidTarget"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(t!("core.diagnostics.invalidTarget"));
    }
    parsed.set_fragment(None);
    let host = normalized_host_from_url(&parsed)?;
    let is_ip = host.parse::<IpAddr>().is_ok();
    Ok(NormalizedDiagnosticTarget {
        host,
        probe_url: parsed.to_string(),
        is_ip,
        display_target: trimmed.to_string(),
    })
}

fn is_non_probeable_target(node: &str) -> bool {
    matches!(
        node.trim().to_ascii_uppercase().as_str(),
        "" | "REJECT" | "REJECT-DROP"
    )
}

/// Look up ASN information for `ip` from a local `ASN.mmdb` file.
/// Returns `(asn_db_available, asn_number, asn_org)`.
pub fn lookup_asn_in_mmdb(path: &Path, ip: IpAddr) -> (bool, Option<u32>, Option<String>) {
    if !path.is_file() {
        return (false, None, None);
    }
    let Ok(reader) = maxminddb::Reader::open_readfile(path) else {
        return (false, None, None);
    };
    match reader.lookup::<maxminddb::geoip2::Asn<'_>>(ip) {
        Ok(record) => (
            true,
            record.autonomous_system_number,
            record.autonomous_system_organization.map(str::to_string),
        ),
        Err(_) => (true, None, None),
    }
}

async fn read_bounded_body(mut response: reqwest::Response) -> Result<String, String> {
    let mut bytes = Vec::with_capacity(256);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| t!("core.diagnostics.egressFetchFailed", e = e.without_url()))?
    {
        let remaining = MAX_EGRESS_BODY_BYTES.saturating_sub(bytes.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        bytes.extend_from_slice(&chunk[..take]);
        if bytes.len() >= MAX_EGRESS_BODY_BYTES {
            break;
        }
    }
    String::from_utf8(bytes).map_err(|_| t!("core.diagnostics.egressInvalidIp"))
}

async fn fetch_egress_ip_via_proxy(mixed_port: u16) -> Result<(IpAddr, String), String> {
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
        .map_err(|e| t!("core.diagnostics.egressFetchFailed", e = e.without_url()))?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(EGRESS_TIMEOUT)
        .build()
        .map_err(|e| t!("core.diagnostics.egressFetchFailed", e = e.without_url()))?;

    let mut last_err = None;
    for endpoint in [PRIMARY_EGRESS_ENDPOINT, FALLBACK_EGRESS_ENDPOINT] {
        match client.get(endpoint).send().await {
            Ok(resp) if resp.status().is_success() => {
                let body = match read_bounded_body(resp).await {
                    Ok(body) => body,
                    Err(err) => {
                        last_err = Some(err);
                        continue;
                    }
                };
                let ip_str = if endpoint == PRIMARY_EGRESS_ENDPOINT {
                    serde_json::from_str::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|v| v.get("ip").and_then(|ip| ip.as_str()).map(str::to_string))
                        .unwrap_or_default()
                } else {
                    body.trim().to_string()
                };
                if let Ok(ip) = ip_str.trim().parse::<IpAddr>() {
                    return Ok((ip, endpoint.to_string()));
                }
                last_err = Some(t!("core.diagnostics.egressInvalidIp"));
            }
            Ok(resp) => {
                last_err = Some(t!(
                    "core.diagnostics.egressFetchFailed",
                    e = format!("HTTP {}", resp.status().as_u16())
                ));
            }
            Err(err) => {
                last_err = Some(t!(
                    "core.diagnostics.egressFetchFailed",
                    e = err.without_url()
                ));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| t!("core.diagnostics.egressInvalidIp")))
}

fn resolve_route_chain_offline(
    mode: &str,
    rule_target: Option<&str>,
    groups: Option<&[ProxyGroupView]>,
    preferred_probe_node: Option<&str>,
) -> (Vec<String>, Option<String>) {
    let leaf_for = |node: &str| (!is_non_probeable_target(node)).then(|| node.to_string());
    if mode == "direct" {
        return (vec!["DIRECT".to_string()], Some("DIRECT".to_string()));
    }

    let initial = if mode == "global" {
        Some("GLOBAL".to_string())
    } else {
        rule_target
            .map(str::trim)
            .filter(|target| !target.is_empty())
            .map(str::to_string)
    };
    let Some(initial) = initial else {
        return match preferred_probe_node
            .map(str::trim)
            .filter(|node| !node.is_empty())
        {
            Some(node) => (vec![node.to_string()], leaf_for(node)),
            None => (Vec::new(), None),
        };
    };

    let Some(groups) = groups else {
        return (vec![initial.clone()], leaf_for(&initial));
    };
    let by_name: std::collections::HashMap<&str, &ProxyGroupView> = groups
        .iter()
        .map(|group| (group.name.as_str(), group))
        .collect();
    let Some(entry) = by_name.get(initial.as_str()) else {
        return (vec![initial.clone()], leaf_for(&initial));
    };

    let mut path = vec![entry.name.clone()];
    let mut seen = std::collections::HashSet::from([entry.name.clone()]);
    let mut cursor = entry.now.trim().to_string();
    while !cursor.is_empty() && !seen.contains(&cursor) {
        path.push(cursor.clone());
        seen.insert(cursor.clone());
        let Some(next) = by_name.get(cursor.as_str()) else {
            break;
        };
        cursor = next.now.trim().to_string();
    }
    let leaf = path.last().and_then(|node| leaf_for(node));
    (path, leaf)
}

/// Run the target-dependent diagnostic stages without holding `state_lock`
/// across network I/O. Egress IP discovery is a separate command so its
/// semantics do not depend on a diagnostic target.
pub async fn run_network_diagnostics(
    core: &CoreManager,
    target: &str,
    probe_node: Option<&str>,
    skip_dns: bool,
    skip_rules: bool,
) -> Result<NetworkDiagnosticsReport, String> {
    let normalized = normalize_diagnostic_target(target)?;
    let normalized_host = normalized.host;
    let probe_url = normalized.probe_url;
    let is_ip = normalized.is_ip;
    let status = core.status().await;
    let core_running = status.core_running;

    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let mode = settings.mode.clone();

    let dns = if skip_dns {
        None
    } else if is_ip {
        Some(DiagnosticDnsStage {
            skipped: true,
            query_name: normalized_host.clone(),
            record_type: "A".to_string(),
            status: None,
            is_fake_ip: false,
            elapsed_ms: None,
            answers: Vec::new(),
            error: None,
        })
    } else if !core_running {
        Some(DiagnosticDnsStage {
            skipped: false,
            query_name: normalized_host.clone(),
            record_type: "A".to_string(),
            status: None,
            is_fake_ip: false,
            elapsed_ms: None,
            answers: Vec::new(),
            error: Some(t!("core.controller.coreNotRunning")),
        })
    } else {
        let started = Instant::now();
        match controller::query_dns(core, &normalized_host, Some("A")).await {
            Ok(resp) => Some(DiagnosticDnsStage {
                skipped: false,
                query_name: resp.name,
                record_type: resp.record_type,
                status: Some(resp.status),
                is_fake_ip: resp.is_fake_ip,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
                answers: resp.answers,
                error: None,
            }),
            Err(err) => Some(DiagnosticDnsStage {
                skipped: false,
                query_name: normalized_host.clone(),
                record_type: "A".to_string(),
                status: None,
                is_fake_ip: false,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
                answers: Vec::new(),
                error: Some(err),
            }),
        }
    };

    let rule_match = if skip_rules {
        None
    } else {
        let composed = core.compose_current_with_overrides(&settings, &overrides, false)?;
        let planned = build_rule_plan_from_composed(composed.as_ref(), &settings, &overrides)?;
        Some(rule_test::evaluate(&planned, &normalized_host))
    };

    let proxy_groups = if core_running {
        controller::fetch_proxies(core)
            .await
            .ok()
            .map(|view| view.groups)
    } else {
        None
    };
    let rule_target = rule_match
        .as_ref()
        .and_then(|result| result.matched.as_ref())
        .map(|matched| matched.target.clone());
    let (route_chain, probe_target) = resolve_route_chain_offline(
        &mode,
        rule_target.as_deref(),
        proxy_groups.as_deref(),
        probe_node,
    );

    let connectivity = match probe_target {
        Some(node) if !is_non_probeable_target(&node) => {
            if !core_running {
                Some(DiagnosticConnectivityStage {
                    node_name: node,
                    target_url: probe_url.clone(),
                    delay_ms: None,
                    reachable: false,
                    error: Some(t!("core.controller.coreNotRunning")),
                })
            } else {
                match controller::test_node_delay_with_url(
                    core,
                    &node,
                    &probe_url,
                    PROBE_TIMEOUT_MS,
                )
                .await
                {
                    Ok(delay_ms) => Some(DiagnosticConnectivityStage {
                        node_name: node,
                        target_url: probe_url.clone(),
                        delay_ms: Some(delay_ms),
                        reachable: true,
                        error: None,
                    }),
                    Err(err) => Some(DiagnosticConnectivityStage {
                        node_name: node,
                        target_url: probe_url.clone(),
                        delay_ms: None,
                        reachable: false,
                        error: Some(err),
                    }),
                }
            }
        }
        _ => None,
    };

    Ok(NetworkDiagnosticsReport {
        target: normalized.display_target,
        normalized_host,
        kind: if is_ip { "ip" } else { "domain" }.to_string(),
        core_running,
        mode,
        route_chain,
        dns,
        rule_match,
        connectivity,
    })
}

/// Query the current egress IP/ASN through the running local mixed port.
/// Independent from any target entered in the diagnostics drawer.
pub async fn run_egress_diagnostics(core: &CoreManager) -> Result<DiagnosticEgressIpStage, String> {
    let status = core.status().await;
    let asn_path = core.paths.root.join(geodata::ASN_FILE);
    let asn_db_available = asn_path.is_file();
    if !status.core_running {
        return Ok(DiagnosticEgressIpStage {
            ip: None,
            asn: None,
            asn_org: None,
            asn_db_available,
            endpoint: PRIMARY_EGRESS_ENDPOINT.to_string(),
            error: Some(t!("core.controller.coreNotRunning")),
        });
    }
    match fetch_egress_ip_via_proxy(status.mixed_port).await {
        Ok((ip, endpoint)) => {
            let (asn_db_available, asn, asn_org) =
                tokio::task::spawn_blocking(move || lookup_asn_in_mmdb(&asn_path, ip))
                    .await
                    .unwrap_or((false, None, None));
            Ok(DiagnosticEgressIpStage {
                ip: Some(ip.to_string()),
                asn,
                asn_org,
                asn_db_available,
                endpoint,
                error: None,
            })
        }
        Err(err) => Ok(DiagnosticEgressIpStage {
            ip: None,
            asn: None,
            asn_org: None,
            asn_db_available,
            endpoint: PRIMARY_EGRESS_ENDPOINT.to_string(),
            error: Some(err),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_domain_ip_and_url_targets_without_credentials() {
        let target = normalize_diagnostic_target("Example.COM.").unwrap();
        assert_eq!(target.host, "example.com");
        assert!(target.probe_url.starts_with("https://example.com"));
        assert!(!target.is_ip);

        let target = normalize_diagnostic_target("1.1.1.1").unwrap();
        assert_eq!(target.host, "1.1.1.1");
        assert_eq!(target.probe_url, "https://1.1.1.1");
        assert!(target.is_ip);

        let target = normalize_diagnostic_target("2606:4700:4700::1111").unwrap();
        assert_eq!(target.host, "2606:4700:4700::1111");
        assert_eq!(target.probe_url, "https://[2606:4700:4700::1111]");
        assert!(target.is_ip);

        let target = normalize_diagnostic_target("Example.COM:8443").unwrap();
        assert_eq!(target.host, "example.com");
        assert_eq!(target.probe_url, "https://example.com:8443/");
        assert!(!target.is_ip);

        let target = normalize_diagnostic_target("[2606:4700:4700::1111]:8443").unwrap();
        assert_eq!(target.host, "2606:4700:4700::1111");
        assert_eq!(target.probe_url, "https://[2606:4700:4700::1111]:8443/");
        assert!(target.is_ip);

        let target = normalize_diagnostic_target("example.com?x=1#frag").unwrap();
        assert_eq!(target.host, "example.com");
        assert_eq!(target.probe_url, "https://example.com/?x=1");

        let target =
            normalize_diagnostic_target("https://user:secret@Sub.Example.com:8443/a?b=1#frag")
                .unwrap();
        assert_eq!(target.host, "sub.example.com");
        assert_eq!(target.probe_url, "https://sub.example.com:8443/a?b=1");
        assert_eq!(target.display_target, target.probe_url);
        assert!(!target.probe_url.contains("secret"));
        assert!(!target.display_target.contains("secret"));
        assert!(!target.is_ip);

        assert!(normalize_diagnostic_target("   ").is_err());
        assert!(normalize_diagnostic_target("ftp://example.com").is_err());
        assert!(normalize_diagnostic_target("bad host").is_err());
        assert!(normalize_diagnostic_target("example.com:bad").is_err());
        assert!(normalize_diagnostic_target("example.com:0").is_err());
        assert!(normalize_diagnostic_target("user:pass@example.com").is_err());
    }

    #[test]
    fn resolves_backend_route_chain_from_group_now_links() {
        let groups = vec![
            ProxyGroupView {
                name: "PROXY".to_string(),
                group_type: "Selector".to_string(),
                now: "HK-01".to_string(),
                all: vec!["HK-01".to_string()],
                icon: None,
                fixed: None,
            },
            ProxyGroupView {
                name: "GLOBAL".to_string(),
                group_type: "Selector".to_string(),
                now: "PROXY".to_string(),
                all: vec!["PROXY".to_string()],
                icon: None,
                fixed: None,
            },
        ];
        let (path, leaf) = resolve_route_chain_offline("rule", Some("PROXY"), Some(&groups), None);
        assert_eq!(path, vec!["PROXY".to_string(), "HK-01".to_string()]);
        assert_eq!(leaf.as_deref(), Some("HK-01"));

        let (path, leaf) = resolve_route_chain_offline("global", None, Some(&groups), None);
        assert_eq!(
            path,
            vec![
                "GLOBAL".to_string(),
                "PROXY".to_string(),
                "HK-01".to_string()
            ]
        );
        assert_eq!(leaf.as_deref(), Some("HK-01"));

        let (path, leaf) = resolve_route_chain_offline("rule", Some("REJECT"), Some(&groups), None);
        assert_eq!(path, vec!["REJECT".to_string()]);
        assert_eq!(leaf, None);

        let (path, leaf) =
            resolve_route_chain_offline("rule", Some("REJECT"), Some(&groups), Some("HK-01"));
        assert_eq!(path, vec!["REJECT".to_string()]);
        assert_eq!(leaf, None);
    }

    #[test]
    fn lookup_asn_reports_unavailable_when_mmdb_missing() {
        let missing = std::env::temp_dir().join(format!(
            "vanta-missing-asn-{}.mmdb",
            uuid::Uuid::new_v4().simple()
        ));
        let (avail, asn, org) = lookup_asn_in_mmdb(&missing, "1.1.1.1".parse::<IpAddr>().unwrap());
        assert!(!avail);
        assert_eq!(asn, None);
        assert_eq!(org, None);
    }

    #[test]
    fn network_diagnostics_report_serializes_camel_case() {
        let report = NetworkDiagnosticsReport {
            target: "example.com".to_string(),
            normalized_host: "example.com".to_string(),
            kind: "domain".to_string(),
            core_running: true,
            mode: "rule".to_string(),
            route_chain: vec!["example.com".to_string()],
            dns: Some(DiagnosticDnsStage {
                skipped: false,
                query_name: "example.com".to_string(),
                record_type: "A".to_string(),
                status: Some(0),
                is_fake_ip: true,
                elapsed_ms: Some(12),
                answers: Vec::new(),
                error: None,
            }),
            rule_match: None,
            connectivity: None,
        };
        let value = serde_json::to_value(report).unwrap();
        assert_eq!(value["normalizedHost"], "example.com");
        assert_eq!(value["coreRunning"], true);
        assert_eq!(value["dns"]["isFakeIp"], true);
        assert_eq!(value["dns"]["elapsedMs"], 12);
    }
}
