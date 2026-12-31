//! Data-plane verification for a freshly applied rule.
//!
//! Declarative artifacts (`overrides.json`, `runtime.yaml`, `mihomo -t`, an HTTP
//! 200 from `PUT /configs`) only prove that the client wrote something. The only
//! evidence that the rule actually governs traffic comes from the core itself:
//! its runtime rule table (`/rules`) and the match record of a real connection
//! (`/connections`, `rule` + `rulePayload` + `chains`).
//!
//! The probe sends one request through the local mixed port after closing the
//! probe host's existing connections, then reads back which rule that connection
//! hit. Every parsed/serialized rule immediately afterward reports what the core
//! decided, not what we wrote.

use crate::core::manager::CoreManager;
use crate::core::models::{RuleVerifyReport, RuleVerifyStatus};
use crate::core::rule_test::split_top_level;
use crate::t;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::HashSet;
use std::time::{Duration, Instant};

const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(40);
const PROBE_TIMEOUT: Duration = Duration::from_millis(2500);
const PROBE_REQUEST_TIMEOUT: Duration = Duration::from_millis(4000);
const HTTP_TIMEOUT: Duration = Duration::from_secs(4);
/// Short per-request timeout while polling `/connections` so a stalled
/// controller cannot stretch the probe far past `PROBE_TIMEOUT`.
const POLL_HTTP_TIMEOUT: Duration = Duration::from_millis(800);
const DEFAULT_PROBE_PORT: u16 = 443;

/// Local controller + proxy endpoints used by the verification probe.
#[derive(Debug, Clone)]
pub(crate) struct VerifyTarget {
    pub controller_base: String,
    pub secret: String,
    pub mixed_port: u16,
    /// Port of the probe request; 443 in production (HTTPS).
    pub probe_port: u16,
}

impl VerifyTarget {
    fn http_client() -> reqwest::Client {
        Self::client_with_timeout(HTTP_TIMEOUT)
    }

    fn client_with_timeout(timeout: Duration) -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .expect("failed to build local controller HTTP client")
    }

    fn authorized(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.secret.is_empty() {
            request
        } else {
            request.bearer_auth(&self.secret)
        }
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        client: &reqwest::Client,
        path: &str,
    ) -> Result<T, String> {
        let url = format!("{}{}", self.controller_base, path);
        let response = self
            .authorized(client.get(url))
            .send()
            .await
            .map_err(|error| format!("controller request failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("controller returned HTTP {}", response.status()));
        }
        response
            .json::<T>()
            .await
            .map_err(|error| format!("controller response parse failed: {error}"))
    }

    async fn delete_connection(&self, client: &reqwest::Client, id: &str) -> Result<(), String> {
        let url = format!("{}/connections/{}", self.controller_base, id);
        let response = self
            .authorized(client.delete(url))
            .send()
            .await
            .map_err(|error| format!("delete connection failed: {error}"))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!(
                "delete connection returned HTTP {}",
                response.status()
            ))
        }
    }

    async fn rules(&self, client: &reqwest::Client) -> Result<Vec<RuntimeRule>, String> {
        #[derive(Deserialize)]
        struct RulesResponse {
            #[serde(default)]
            rules: Vec<RuleDto>,
        }
        #[derive(Deserialize)]
        struct RuleDto {
            #[serde(rename = "type", default)]
            rule_type: String,
            #[serde(default)]
            payload: String,
            #[serde(default)]
            proxy: String,
        }
        let raw: RulesResponse = self.get_json(client, "/rules").await?;
        Ok(raw
            .rules
            .into_iter()
            .enumerate()
            .map(|(index, rule)| RuntimeRule {
                position: index + 1,
                rule_type: rule.rule_type,
                payload: rule.payload,
                proxy: rule.proxy,
            })
            .collect())
    }

    async fn connections(
        &self,
        client: &reqwest::Client,
    ) -> Result<Vec<RawConnectionEntry>, String> {
        #[derive(Deserialize)]
        struct ConnectionsResponse {
            #[serde(default)]
            connections: Option<Vec<RawConnectionEntry>>,
        }
        let raw: ConnectionsResponse = self.get_json(client, "/connections").await?;
        Ok(raw.connections.unwrap_or_default())
    }
}

/// A rule as reported by the core's `/rules` endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RuntimeRule {
    /// 1-based position in the runtime rule table.
    pub position: usize,
    pub rule_type: String,
    pub payload: String,
    pub proxy: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawConnectionEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub metadata: RawConnectionMetadata,
    #[serde(default)]
    pub rule: String,
    #[serde(default)]
    pub rule_payload: String,
    #[serde(default)]
    pub chains: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawConnectionMetadata {
    #[serde(default)]
    pub host: String,
    #[serde(rename = "destinationIP", default)]
    pub destination_ip: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedRule {
    /// Normalized rule type, e.g. `domainsuffix`, `ipcidr`, `match`.
    pub rule_type: String,
    pub payload: String,
    pub target: String,
}

/// Mirrors `normalizeRuleType` in `src/lib/ruleRuntime.ts`.
pub(crate) fn normalize_rule_type(rule_type: &str) -> String {
    let mut normalized: String = rule_type
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect();
    if normalized == "final" {
        normalized = "match".to_string();
    }
    if normalized == "ipcidr6" {
        normalized = "ipcidr".to_string();
    }
    if normalized == "srcipcidr6" {
        normalized = "srcipcidr".to_string();
    }
    normalized
}

fn normalize_payload(payload: &str) -> String {
    payload.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn payload_matches(rule_type: &str, left: &str, right: &str) -> bool {
    let left = normalize_payload(left);
    let right = normalize_payload(right);
    if rule_type.starts_with("domain") {
        left.eq_ignore_ascii_case(&right)
    } else {
        left == right
    }
}

/// Parse a rule line into `(normalized type, payload, target)`.
pub(crate) fn parse_rule_line(line: &str) -> Option<ParsedRule> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let parts = split_top_level(trimmed);
    let root_type = parts.first()?.trim();
    if root_type.is_empty() {
        return None;
    }
    let rule_type = normalize_rule_type(root_type);
    if rule_type == "match" {
        return Some(ParsedRule {
            rule_type,
            payload: String::new(),
            target: parts.get(1)?.trim().to_string(),
        });
    }
    if parts.len() < 3 {
        return None;
    }
    Some(ParsedRule {
        rule_type,
        payload: parts[1].trim().to_string(),
        target: parts[2].trim().to_string(),
    })
}

/// Locate the expected rule in the core's runtime rule table.
/// Returns its 1-based position.
pub(crate) fn find_runtime_rule(rules: &[RuntimeRule], expected: &ParsedRule) -> Option<usize> {
    rules
        .iter()
        .find(|rule| {
            normalize_rule_type(&rule.rule_type) == expected.rule_type
                && payload_matches(&expected.rule_type, &rule.payload, &expected.payload)
                && rule.proxy.trim() == expected.target
        })
        .map(|rule| rule.position)
}

fn connection_hosts(entry: &RawConnectionEntry) -> Vec<String> {
    let mut hosts = Vec::new();
    let host = entry.metadata.host.trim();
    if !host.is_empty() {
        hosts.push(host.to_string());
    }
    let destination = entry.metadata.destination_ip.trim();
    if !destination.is_empty() {
        hosts.push(destination.to_string());
    }
    hosts
}

fn rule_target_for(entry: &RawConnectionEntry, rules: &[RuntimeRule]) -> Option<String> {
    let connection_type = normalize_rule_type(&entry.rule);
    rules
        .iter()
        .find(|rule| {
            normalize_rule_type(&rule.rule_type) == connection_type
                && payload_matches(&connection_type, &rule.payload, &entry.rule_payload)
        })
        .map(|rule| rule.proxy.trim().to_string())
}

/// Whether the rule reported on an observed connection is the one we applied.
pub(crate) fn observation_matches(
    expected: &ParsedRule,
    entry: &RawConnectionEntry,
    rules: &[RuntimeRule],
) -> bool {
    let matched_type = normalize_rule_type(&entry.rule);
    if matched_type != expected.rule_type {
        return false;
    }
    if !payload_matches(&matched_type, &entry.rule_payload, &expected.payload) {
        return false;
    }
    match rule_target_for(entry, rules) {
        Some(target) => target == expected.target,
        None => true,
    }
}

/// Host used when the caller did not provide one (domain and IP rules only).
pub(crate) fn default_probe_host(line: &str) -> Option<String> {
    let parsed = parse_rule_line(line)?;
    match parsed.rule_type.as_str() {
        "domain" | "domainsuffix" => {
            let payload = parsed.payload.trim();
            if payload.is_empty() {
                None
            } else {
                Some(payload.to_string())
            }
        }
        "ipcidr" => parsed
            .payload
            .split('/')
            .next()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        _ => None,
    }
}

async fn probe_through_mixed_port(mixed_port: u16, probe_port: u16, host: &str) {
    let proxy = format!("http://127.0.0.1:{mixed_port}");
    let Ok(proxy) = reqwest::Proxy::all(&proxy) else {
        return;
    };
    let Ok(client) = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(PROBE_REQUEST_TIMEOUT)
        .build()
    else {
        return;
    };
    let authority = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let url = format!("https://{authority}:{probe_port}/");
    // HEAD keeps the probe side-effect free on the target while still creating
    // the connection the core records in `/connections`.
    let _ = client.head(&url).send().await;
}

fn base_report(status: RuleVerifyStatus) -> RuleVerifyReport {
    RuleVerifyReport {
        status,
        rule_position: None,
        closed_connections: 0,
        matched_type: None,
        matched_payload: None,
        matched_target: None,
        chains: Vec::new(),
        probe_ms: None,
        probe_host: None,
    }
}

fn unavailable_report(probe_host: Option<&str>) -> RuleVerifyReport {
    RuleVerifyReport {
        probe_host: probe_host.map(str::to_string),
        ..base_report(RuleVerifyStatus::Unavailable)
    }
}

fn entry_matches_host(entry: &RawConnectionEntry, host: &str) -> bool {
    connection_hosts(entry)
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(host))
}

async fn close_host_connections(
    target: &VerifyTarget,
    client: &reqwest::Client,
    host: &str,
    entries: &[RawConnectionEntry],
) -> usize {
    let mut closed = 0;
    for entry in entries
        .iter()
        .filter(|entry| entry_matches_host(entry, host))
    {
        if target.delete_connection(client, &entry.id).await.is_ok() {
            closed += 1;
        }
    }
    closed
}

/// Fire the probe and poll `/connections` until the fresh connection shows up.
async fn probe_and_observe(
    target: &VerifyTarget,
    poll_client: &reqwest::Client,
    host: &str,
    previous_ids: &HashSet<String>,
) -> Option<(RawConnectionEntry, Option<u64>)> {
    let started = Instant::now();
    let probe = tokio::spawn({
        let mixed_port = target.mixed_port;
        let probe_port = target.probe_port;
        let host = host.to_string();
        async move {
            probe_through_mixed_port(mixed_port, probe_port, &host).await;
        }
    });

    let mut observed = None;
    loop {
        if let Ok(entries) = target.connections(poll_client).await {
            if let Some(entry) = entries
                .into_iter()
                .find(|entry| !previous_ids.contains(&entry.id) && entry_matches_host(entry, host))
            {
                observed = Some((entry, Some(started.elapsed().as_millis() as u64)));
                break;
            }
        }
        if started.elapsed() >= PROBE_TIMEOUT {
            break;
        }
        tokio::time::sleep(PROBE_POLL_INTERVAL).await;
    }
    probe.abort();
    observed
}

/// Apply-then-observe verification against explicit controller/proxy endpoints.
pub(crate) async fn verify_against(
    target: &VerifyTarget,
    rule_line: &str,
    probe_host: Option<&str>,
    close_existing: bool,
) -> Result<RuleVerifyReport, String> {
    let expected = parse_rule_line(rule_line).ok_or_else(|| t!("core.rule.invalidRuleFormat"))?;
    let requested_host = probe_host
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let client = VerifyTarget::http_client();
    let poll_client = VerifyTarget::client_with_timeout(POLL_HTTP_TIMEOUT);
    let Ok(rules) = target.rules(&client).await else {
        return Ok(unavailable_report(requested_host.as_deref()));
    };
    let host = requested_host.or_else(|| default_probe_host(rule_line));
    let Some(rule_position) = find_runtime_rule(&rules, &expected) else {
        return Ok(RuleVerifyReport {
            probe_host: host,
            ..base_report(RuleVerifyStatus::NotLoaded)
        });
    };
    let Some(host) = host else {
        return Ok(RuleVerifyReport {
            rule_position: Some(rule_position),
            ..base_report(RuleVerifyStatus::Loaded)
        });
    };

    let before = target.connections(&client).await.unwrap_or_default();
    let previous_ids: HashSet<String> = before.iter().map(|entry| entry.id.clone()).collect();
    let closed_connections = if close_existing {
        close_host_connections(target, &client, &host, &before).await
    } else {
        0
    };

    let Some((entry, probe_ms)) =
        probe_and_observe(target, &poll_client, &host, &previous_ids).await
    else {
        return Ok(RuleVerifyReport {
            rule_position: Some(rule_position),
            closed_connections,
            probe_host: Some(host),
            ..base_report(RuleVerifyStatus::NotObserved)
        });
    };

    // Clean up the probe connection so it never pollutes the user's connection list.
    let _ = target.delete_connection(&client, &entry.id).await;
    let matched_type = if entry.rule.trim().is_empty() {
        None
    } else {
        Some(entry.rule.clone())
    };
    let matched_payload = Some(entry.rule_payload.clone());
    let matched_target = rule_target_for(&entry, &rules);
    let status = if observation_matches(&expected, &entry, &rules) {
        RuleVerifyStatus::Verified
    } else {
        RuleVerifyStatus::Mismatched
    };
    Ok(RuleVerifyReport {
        status,
        rule_position: Some(rule_position),
        closed_connections,
        matched_type,
        matched_payload,
        matched_target,
        chains: entry.chains,
        probe_ms,
        probe_host: Some(host),
    })
}

/// Apply-then-observe verification for one rule line.
///
/// * `probe_host`: host to exercise a new connection for; when omitted a host is
///   derived for domain / IP rules and other rule types stay `Loaded` only.
/// * `close_existing`: close pre-existing connections for `probe_host` first so
///   the probe is guaranteed to be a fresh decision.
pub async fn verify_rule_effect(
    core: &CoreManager,
    rule_line: &str,
    probe_host: Option<&str>,
    close_existing: bool,
) -> Result<RuleVerifyReport, String> {
    let requested_host = probe_host
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if !core.status().await.core_running {
        return Ok(unavailable_report(requested_host.as_deref()));
    }
    let (controller_base, secret, mixed_port) = {
        let settings = core.settings.lock().await;
        (
            format!("http://127.0.0.1:{}", settings.controller_port),
            settings.controller_secret.clone(),
            settings.mixed_port,
        )
    };
    let target = VerifyTarget {
        controller_base,
        secret,
        mixed_port,
        probe_port: DEFAULT_PROBE_PORT,
    };
    verify_against(&target, rule_line, probe_host, close_existing).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime_rule(position: usize, rule_type: &str, payload: &str, proxy: &str) -> RuntimeRule {
        RuntimeRule {
            position,
            rule_type: rule_type.to_string(),
            payload: payload.to_string(),
            proxy: proxy.to_string(),
        }
    }

    fn observed(rule: &str, payload: &str, chains: &[&str]) -> RawConnectionEntry {
        RawConnectionEntry {
            id: "probe".into(),
            metadata: RawConnectionMetadata {
                host: "www.example.com".into(),
                destination_ip: "1.1.1.1".into(),
            },
            rule: rule.into(),
            rule_payload: payload.into(),
            chains: chains.iter().map(|name| name.to_string()).collect(),
        }
    }

    #[test]
    fn parses_domain_ip_and_match_lines() {
        assert_eq!(
            parse_rule_line("DOMAIN-SUFFIX,Example.COM,PROXY").unwrap(),
            ParsedRule {
                rule_type: "domainsuffix".into(),
                payload: "Example.COM".into(),
                target: "PROXY".into(),
            }
        );
        assert_eq!(
            parse_rule_line("IP-CIDR6,2001:db8::/32,DIRECT,no-resolve")
                .unwrap()
                .rule_type,
            "ipcidr"
        );
        assert_eq!(
            parse_rule_line("MATCH,PROXY").unwrap(),
            ParsedRule {
                rule_type: "match".into(),
                payload: String::new(),
                target: "PROXY".into(),
            }
        );
        assert!(parse_rule_line("# comment").is_none());
        assert!(parse_rule_line("DOMAIN,example.com").is_none());
    }

    #[test]
    fn finds_runtime_rule_by_normalized_type_payload_and_target() {
        let rules = vec![
            runtime_rule(1, "DomainSuffix", "example.com", "DIRECT"),
            runtime_rule(2, "DomainSuffix", "example.com", "PROXY"),
        ];
        let expected = parse_rule_line("DOMAIN-SUFFIX,example.com,PROXY").unwrap();
        assert_eq!(find_runtime_rule(&rules, &expected), Some(2));
        let missing = parse_rule_line("DOMAIN-SUFFIX,example.com,REJECT").unwrap();
        assert_eq!(find_runtime_rule(&rules, &missing), None);
    }

    #[test]
    fn matches_observation_only_when_the_applied_rule_decided() {
        let rules = vec![
            runtime_rule(1, "DomainKeyword", "example", "DIRECT"),
            runtime_rule(2, "DomainSuffix", "example.com", "PROXY"),
            runtime_rule(3, "Match", "", "PROXY"),
        ];
        let expected = parse_rule_line("DOMAIN-SUFFIX,example.com,PROXY").unwrap();
        let applied = observed("DomainSuffix", "example.com", &["node", "PROXY"]);
        assert!(observation_matches(&expected, &applied, &rules));

        let shadowed = observed("DomainKeyword", "example", &["node", "DIRECT"]);
        assert!(!observation_matches(&expected, &shadowed, &rules));

        // A runtime rule with the same type/payload but a different target is not ours.
        let other_expected = parse_rule_line("DOMAIN-SUFFIX,example.com,REJECT").unwrap();
        let other_target = observed("DomainSuffix", "example.com", &["node", "PROXY"]);
        assert!(!observation_matches(&other_expected, &other_target, &rules));
    }

    #[test]
    fn derives_probe_host_for_domain_and_ip_rules_only() {
        assert_eq!(
            default_probe_host("DOMAIN-SUFFIX,example.com,PROXY").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            default_probe_host("IP-CIDR,1.2.3.4/32,PROXY").as_deref(),
            Some("1.2.3.4")
        );
        assert_eq!(
            default_probe_host("IP-CIDR,1.2.3.0/24,PROXY").as_deref(),
            Some("1.2.3.0")
        );
        assert_eq!(default_probe_host("PROCESS-NAME,Telegram,DIRECT"), None);
        assert_eq!(default_probe_host("RULE-SET,ads,REJECT"), None);
    }
}

/// Data-plane regression tests that start the bundled Mihomo binary (when
/// available) and assert what the core actually reports for a probed connection.
/// They skip themselves on machines without a Mihomo sidecar binary.
#[cfg(test)]
mod data_plane_tests {
    use super::*;
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn find_binary() -> Option<PathBuf> {
        if let Ok(path) = std::env::var("MIHOMO_BIN") {
            if Path::new(&path).is_file() {
                return Some(PathBuf::from(path));
            }
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries");
        let mut candidates: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("mihomo-"))
            })
            .collect();
        candidates.sort();
        candidates.into_iter().next()
    }

    fn free_port() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        listener.local_addr().expect("local addr").port()
    }

    /// Accept connections and keep them open without speaking TLS, so a proxied
    /// HTTPS attempt stays visible in `/connections` long enough to observe.
    fn hold_open_listener() -> (u16, Arc<Mutex<Vec<std::net::TcpStream>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind hold listener");
        let port = listener.local_addr().expect("hold listener addr").port();
        let held: Arc<Mutex<Vec<std::net::TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let stash = Arc::clone(&held);
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                if let Ok(mut guard) = stash.lock() {
                    guard.push(stream);
                }
            }
        });
        (port, held)
    }

    /// Retries a verification until it reports `expected`, absorbing the
    /// transient `NotObserved`/`Unavailable` results a loaded machine can
    /// produce while the core settles. Also returns the highest count of
    /// pre-existing connections closed across attempts (a retry has none left).
    async fn verify_until(
        target: &VerifyTarget,
        rule: &str,
        host: Option<&str>,
        close_existing: bool,
        expected: RuleVerifyStatus,
    ) -> (RuleVerifyReport, usize) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut closed = 0usize;
        loop {
            let report = verify_against(target, rule, host, close_existing)
                .await
                .expect("verify rule");
            closed = closed.max(report.closed_connections);
            if report.status == expected {
                return (report, closed);
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected:?} for `{rule}`, got {:?}",
                report.status
            );
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// Polls `/connections` until a connection for `host` shows up (or the
    /// deadline passes), so the test never races the core's bookkeeping.
    async fn wait_for_host_connection(
        target: &VerifyTarget,
        client: &reqwest::Client,
        host: &str,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(entries) = target.connections(client).await {
                if entries.iter().any(|entry| entry_matches_host(entry, host)) {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    async fn wait_for_controller(target: &VerifyTarget) {
        let client = VerifyTarget::http_client();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let request =
                target.authorized(client.get(format!("{}/version", target.controller_base)));
            if let Ok(response) = request.send().await {
                if response.status().is_success() {
                    return;
                }
            }
            assert!(
                Instant::now() < deadline,
                "mihomo controller did not become ready"
            );
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    #[tokio::test]
    async fn verify_against_real_mihomo_reports_observed_match() {
        let Some(binary) = find_binary() else {
            if std::env::var("REQUIRE_MIHOMO_TESTS").is_ok_and(|value| value == "1") {
                panic!("no Mihomo binary found while REQUIRE_MIHOMO_TESTS=1");
            }
            eprintln!("skipping data-plane test: no Mihomo binary found");
            return;
        };
        let (hold_port, _held) = hold_open_listener();
        let controller_port = free_port();
        let mixed_port = free_port();
        let dir = std::env::temp_dir().join(format!("vanta-verify-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let config = format!(
            "mixed-port: {mixed_port}\n\
             allow-lan: false\n\
             mode: rule\n\
             log-level: warning\n\
             external-controller: 127.0.0.1:{controller_port}\n\
             secret: verify-secret\n\
             hosts:\n  verify.test: 127.0.0.1\n\
             proxies: []\n\
             proxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\n\
             rules:\n  - DOMAIN,verify.test,DIRECT\n  - DOMAIN-SUFFIX,verify.test,PROXY\n  - MATCH,PROXY\n"
        );
        let config_path = dir.join("config.yaml");
        std::fs::write(&config_path, config).expect("write config");
        let child = Command::new(&binary)
            .arg("-d")
            .arg(&dir)
            .arg("-f")
            .arg(&config_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn mihomo");
        let _guard = ChildGuard(child);
        let target = VerifyTarget {
            controller_base: format!("http://127.0.0.1:{controller_port}"),
            secret: "verify-secret".into(),
            mixed_port,
            probe_port: hold_port,
        };
        wait_for_controller(&target).await;
        let client = VerifyTarget::http_client();

        // The narrower DOMAIN rule (position 1) wins over the expected
        // DOMAIN-SUFFIX rule (position 2): the probe must report that mismatch.
        let (shadowed, _) = verify_until(
            &target,
            "DOMAIN-SUFFIX,verify.test,PROXY",
            Some("verify.test"),
            true,
            RuleVerifyStatus::Mismatched,
        )
        .await;
        assert_eq!(shadowed.status, RuleVerifyStatus::Mismatched);
        assert_eq!(shadowed.rule_position, Some(2));
        assert_eq!(shadowed.matched_type.as_deref(), Some("Domain"));
        assert_eq!(shadowed.matched_payload.as_deref(), Some("verify.test"));
        assert_eq!(shadowed.matched_target.as_deref(), Some("DIRECT"));

        // Open a pre-existing connection through the mixed port and wait until
        // the core lists it, then verify the rule that actually governs it.
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}")).expect("proxy");
        let probe_client = reqwest::Client::builder()
            .proxy(proxy)
            .timeout(Duration::from_secs(6))
            .build()
            .expect("probe client");
        let url = format!("https://verify.test:{hold_port}/");
        let pre_existing = tokio::spawn({
            let client = probe_client.clone();
            let url = url.clone();
            async move {
                let _ = client.get(&url).send().await;
            }
        });
        assert!(
            wait_for_host_connection(&target, &client, "verify.test").await,
            "pre-existing connection was not observed"
        );

        let (verified, closed_connections) = verify_until(
            &target,
            "DOMAIN,verify.test,DIRECT",
            Some("verify.test"),
            true,
            RuleVerifyStatus::Verified,
        )
        .await;
        assert_eq!(verified.status, RuleVerifyStatus::Verified);
        assert_eq!(verified.rule_position, Some(1));
        assert!(closed_connections >= 1);
        assert_eq!(verified.matched_type.as_deref(), Some("Domain"));
        assert_eq!(verified.matched_payload.as_deref(), Some("verify.test"));
        assert_eq!(verified.matched_target.as_deref(), Some("DIRECT"));
        assert!(verified.probe_ms.is_some());

        pre_existing.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod rule_type_contract_tests {
    use super::normalize_rule_type;

    #[test]
    fn rule_type_normalization_matches_ts_contract_vectors() {
        for (input, expected) in [
            (" FINAL ", "match"),
            ("Match", "match"),
            ("IP-CIDR6", "ipcidr"),
            ("ip cidr 6", "ipcidr"),
            ("SRC-IP-CIDR6", "srcipcidr"),
            ("DOMAIN-SUFFIX", "domainsuffix"),
            ("PROCESS-NAME", "processname"),
        ] {
            assert_eq!(normalize_rule_type(input), expected, "input: {input}");
        }
    }
}
