//! Mihomo controller HTTP client.
//!
//! All webview-facing controller operations go through these functions so the
//! controller secret never leaves the Rust side.

use crate::core::manager::CoreManager;
use crate::core::models::{
    is_valid_delay_test_url, DnsQueryAnswerView, DnsQueryResponseView, MihomoProxiesView,
    ProxyGroupView, ProxyNodeView, ProxyProviderSubscriptionInfoView, ProxyProviderSummaryView,
    RuleHitExtraView, RuleItemView, RuleProviderSummaryView, DEFAULT_DELAY_TEST_URL,
};
use crate::core::runtime_dns::RuntimeDnsConfig;
use crate::t;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::time::Duration;
use url::Url;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_DELAY_TIMEOUT_MS: &str = "5000";
/// Inline rule-provider payloads are a preview only; never retain more than
/// this many entries from a controller response in memory / over IPC.
const MAX_RULE_PROVIDER_PAYLOAD_PREVIEW: usize = 500;
const GROUP_TYPES: [&str; 6] = [
    "Selector",
    "URLTest",
    "Fallback",
    "LoadBalance",
    "Relay",
    "Smart",
];

struct Endpoint {
    base: String,
    secret: String,
    delay_test_url: String,
}

async fn endpoint(core: &CoreManager) -> Endpoint {
    let settings = core.settings.lock().await;
    let delay_test_url = if is_valid_delay_test_url(&settings.delay_test_url) {
        settings.delay_test_url.trim().to_string()
    } else {
        DEFAULT_DELAY_TEST_URL.to_string()
    };
    Endpoint {
        base: format!("http://127.0.0.1:{}", settings.controller_port),
        secret: settings.controller_secret.clone(),
        delay_test_url,
    }
}

fn controller_url(base: &str, path: &str) -> Result<Url, String> {
    Url::parse(&format!("{base}{path}")).map_err(|_| t!("core.controller.invalidApiUrl"))
}

fn path_url(base: &str, root: &str, segment: &str, suffix: &[&str]) -> Result<Url, String> {
    if segment.is_empty() || segment == "." || segment == ".." {
        return Err(t!("core.controller.invalidApiUrl"));
    }
    let mut url = controller_url(base, root)?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| t!("core.controller.invalidApiUrl"))?;
        segments.pop_if_empty().push(segment).extend(suffix);
    }
    Ok(url)
}

fn apply_auth(request: reqwest::RequestBuilder, secret: &str) -> reqwest::RequestBuilder {
    if secret.is_empty() {
        request
    } else {
        request.bearer_auth(secret)
    }
}

fn delay_query(url: &mut Url, test_url: &str) {
    url.query_pairs_mut()
        .append_pair("url", test_url)
        .append_pair("timeout", DEFAULT_DELAY_TIMEOUT_MS);
}

async fn ensure_success(response: reqwest::Response) -> Result<reqwest::Response, String> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    Err(t!(
        "core.controller.apiReturnedError",
        status = status,
        body = body.trim()
    ))
}

async fn parse_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, String> {
    response
        .json::<T>()
        .await
        .map_err(|e| t!("core.controller.invalidResponse", e = e))
}

fn send_error(err: reqwest::Error) -> String {
    t!("core.controller.apiRequestFailed", e = err)
}

async fn send_checked_with_timeout(
    request: reqwest::RequestBuilder,
    secret: &str,
    timeout: Duration,
) -> Result<reqwest::Response, String> {
    let response = apply_auth(request, secret)
        .timeout(timeout)
        .send()
        .await
        .map_err(send_error)?;
    ensure_success(response).await
}

async fn send_checked(
    request: reqwest::RequestBuilder,
    secret: &str,
) -> Result<reqwest::Response, String> {
    send_checked_with_timeout(request, secret, REQUEST_TIMEOUT).await
}

// ---------- Raw controller payloads ----------

#[derive(Debug, Deserialize)]
struct RawProxyHistory {
    #[serde(default)]
    delay: i64,
}

#[derive(Debug, Deserialize)]
struct RawProxy {
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    udp: bool,
    #[serde(default)]
    now: Option<String>,
    #[serde(default)]
    fixed: Option<String>,
    #[serde(default)]
    all: Option<Vec<String>>,
    #[serde(default)]
    history: Vec<RawProxyHistory>,
    #[serde(default)]
    icon: Option<String>,
}

#[derive(Debug, Default)]
struct OrderedProxies(Vec<(String, RawProxy)>);

impl<'de> Deserialize<'de> for OrderedProxies {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OrderedProxiesVisitor;

        impl<'de> serde::de::Visitor<'de> for OrderedProxiesVisitor {
            type Value = OrderedProxies;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a map of proxy definitions")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut entries = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, RawProxy>()? {
                    entries.push((key, value));
                }
                Ok(OrderedProxies(entries))
            }
        }

        deserializer.deserialize_map(OrderedProxiesVisitor)
    }
}

#[derive(Debug, Deserialize)]
struct RawProxiesResponse {
    #[serde(default)]
    proxies: OrderedProxies,
}

#[derive(Debug, Deserialize)]
struct RawRulesResponse {
    #[serde(default)]
    rules: Vec<RawRule>,
}

#[derive(Debug, Deserialize)]
struct RawRule {
    #[serde(rename = "type", default)]
    rule_type: String,
    #[serde(default)]
    payload: String,
    #[serde(default)]
    proxy: String,
    #[serde(default)]
    size: Option<i64>,
    #[serde(default)]
    extra: Option<RuleHitExtraView>,
}

#[derive(Debug, Deserialize)]
struct RawRuleProvidersResponse {
    #[serde(default)]
    providers: BTreeMap<String, RawRuleProvider>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRuleProvider {
    #[serde(default)]
    name: String,
    #[serde(default)]
    behavior: String,
    #[serde(default)]
    format: String,
    #[serde(default)]
    rule_count: Option<u64>,
    #[serde(rename = "type", default)]
    provider_type: String,
    #[serde(default)]
    vehicle_type: String,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    payload: Option<BoundedPayload>,
}

/// Bounded `Vec<String>` deserializer: keeps at most
/// [`MAX_RULE_PROVIDER_PAYLOAD_PREVIEW`] entries and drains (without
/// allocating strings for) the rest of the sequence.
#[derive(Debug)]
struct BoundedPayload(Vec<String>);

impl<'de> Deserialize<'de> for BoundedPayload {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct BoundedPayloadVisitor;

        impl<'de> serde::de::Visitor<'de> for BoundedPayloadVisitor {
            type Value = BoundedPayload;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a list of rule strings")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut entries = Vec::with_capacity(MAX_RULE_PROVIDER_PAYLOAD_PREVIEW.min(64));
                while entries.len() < MAX_RULE_PROVIDER_PAYLOAD_PREVIEW {
                    match seq.next_element::<String>()? {
                        Some(entry) => entries.push(entry),
                        None => return Ok(BoundedPayload(entries)),
                    }
                }
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(BoundedPayload(entries))
            }
        }

        deserializer.deserialize_seq(BoundedPayloadVisitor)
    }
}

#[derive(Debug, Deserialize)]
struct DelayResponse {
    #[serde(default)]
    delay: i64,
}

#[derive(Debug, Deserialize)]
struct RawProxyProvidersResponse {
    #[serde(default)]
    providers: BTreeMap<String, RawProxyProvider>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProxyProviderSubscriptionInfo {
    #[serde(default, alias = "Upload")]
    upload: u64,
    #[serde(default, alias = "Download")]
    download: u64,
    #[serde(default, alias = "Total")]
    total: u64,
    #[serde(default, alias = "Expire")]
    expire: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProxyProvider {
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    provider_type: String,
    #[serde(default)]
    vehicle_type: String,
    #[serde(default)]
    proxies: Vec<serde_json::Value>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    subscription_info: Option<RawProxyProviderSubscriptionInfo>,
}

#[derive(Debug, Deserialize)]
struct RawDnsQueryResponse {
    #[serde(rename = "Status", default)]
    status: u32,
    #[serde(rename = "Answer", default)]
    answer: Option<Vec<RawDnsAnswer>>,
}

#[derive(Debug, Deserialize)]
struct RawDnsAnswer {
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    record_type: u32,
    #[serde(rename = "TTL", default)]
    ttl: u32,
    #[serde(default)]
    data: String,
}

// ---------- Pure transformations ----------

fn build_proxies_view(raw: RawProxiesResponse) -> MihomoProxiesView {
    let (global_order, global_group) = raw
        .proxies
        .0
        .iter()
        .find(|(key, _)| key == "GLOBAL")
        .map(|(key, group)| {
            let all = group.all.clone().unwrap_or_default();
            let global_group = GROUP_TYPES
                .contains(&group.kind.as_str())
                .then(|| ProxyGroupView {
                    name: if group.name.is_empty() {
                        key.clone()
                    } else {
                        group.name.clone()
                    },
                    group_type: group.kind.clone(),
                    now: group
                        .now
                        .clone()
                        .unwrap_or_else(|| all.first().cloned().unwrap_or_default()),
                    all: all.clone(),
                    icon: group.icon.clone(),
                    fixed: group.fixed.clone(),
                });
            (all, global_group)
        })
        .unwrap_or_default();

    let mut nodes: BTreeMap<String, ProxyNodeView> = BTreeMap::new();
    let mut ordered_groups: Vec<ProxyGroupView> = Vec::new();
    let mut group_indices: HashMap<String, usize> = HashMap::new();

    for (key, item) in raw.proxies.0 {
        let name = if item.name.is_empty() { key } else { item.name };
        let delay = item.history.last().map(|entry| entry.delay);
        let node_type = if item.kind.is_empty() {
            "Unknown".to_string()
        } else {
            item.kind.clone()
        };
        nodes.insert(
            name.clone(),
            ProxyNodeView {
                name: name.clone(),
                node_type,
                udp: item.udp,
                delay,
            },
        );

        if GROUP_TYPES.contains(&item.kind.as_str()) && name != "GLOBAL" {
            if let Some(all) = item.all {
                let now = item
                    .now
                    .unwrap_or_else(|| all.first().cloned().unwrap_or_default());
                let group = ProxyGroupView {
                    name: name.clone(),
                    group_type: item.kind,
                    now,
                    all,
                    icon: item.icon,
                    fixed: item.fixed,
                };
                if let Some(&index) = group_indices.get(&name) {
                    ordered_groups[index] = group;
                } else {
                    group_indices.insert(name, ordered_groups.len());
                    ordered_groups.push(group);
                }
            }
        }
    }

    let mut groups: Vec<ProxyGroupView> = Vec::new();
    let mut seen = HashSet::new();
    for candidate in global_order {
        if let Some(&index) = group_indices.get(&candidate) {
            if seen.insert(candidate) {
                groups.push(ordered_groups[index].clone());
            }
        }
    }
    for group in ordered_groups {
        if seen.insert(group.name.clone()) {
            groups.push(group);
        }
    }

    MihomoProxiesView {
        groups,
        nodes,
        global_group,
    }
}

fn build_rules_view(raw: RawRulesResponse) -> Vec<RuleItemView> {
    raw.rules
        .into_iter()
        .enumerate()
        .map(|(index, rule)| RuleItemView {
            id: index + 1,
            rule_type: rule.rule_type,
            payload: rule.payload,
            proxy: rule.proxy,
            size: rule.size,
            extra: rule.extra,
        })
        .collect()
}

fn build_rule_providers_view(raw: RawRuleProvidersResponse) -> Vec<RuleProviderSummaryView> {
    raw.providers
        .into_iter()
        .map(|(key, provider)| {
            let updated_at = provider
                .updated_at
                .as_deref()
                .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
                .map(|parsed| parsed.timestamp_millis())
                .filter(|millis| *millis > 0);
            RuleProviderSummaryView {
                name: if provider.name.is_empty() {
                    key
                } else {
                    provider.name
                },
                behavior: if provider.behavior.is_empty() {
                    "—".to_string()
                } else {
                    provider.behavior
                },
                format: if provider.format.is_empty() {
                    "—".to_string()
                } else {
                    provider.format
                },
                rule_count: provider.rule_count.unwrap_or(0),
                provider_type: if provider.provider_type.is_empty() {
                    "—".to_string()
                } else {
                    provider.provider_type
                },
                vehicle_type: if provider.vehicle_type.is_empty() {
                    "—".to_string()
                } else {
                    provider.vehicle_type
                },
                updated_at,
                payload: provider.payload.map(|payload| payload.0),
            }
        })
        .collect()
}

fn parse_rfc3339_millis(raw: Option<&str>) -> Option<i64> {
    raw.and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
        .map(|parsed| parsed.timestamp_millis())
        .filter(|millis| *millis > 0)
}

fn build_proxy_providers_view(raw: RawProxyProvidersResponse) -> Vec<ProxyProviderSummaryView> {
    raw.providers
        .into_iter()
        .filter(|(_, provider)| !provider.vehicle_type.eq_ignore_ascii_case("Compatible"))
        .map(|(key, provider)| {
            let subscription_info =
                provider
                    .subscription_info
                    .map(|info| ProxyProviderSubscriptionInfoView {
                        upload: info.upload,
                        download: info.download,
                        total: info.total,
                        expire: info
                            .expire
                            .filter(|secs| *secs > 0)
                            .map(|secs| secs.saturating_mul(1000)),
                    });
            ProxyProviderSummaryView {
                name: if provider.name.is_empty() {
                    key
                } else {
                    provider.name
                },
                provider_type: if provider.provider_type.is_empty() {
                    "—".to_string()
                } else {
                    provider.provider_type
                },
                vehicle_type: if provider.vehicle_type.is_empty() {
                    "—".to_string()
                } else {
                    provider.vehicle_type
                },
                proxy_count: provider.proxies.len(),
                updated_at: parse_rfc3339_millis(provider.updated_at.as_deref()),
                subscription_info,
            }
        })
        .collect()
}

fn ip_in_cidr(ip: IpAddr, cidr: &str) -> bool {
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

fn is_valid_dns_record_type(record_type: &str) -> bool {
    matches!(
        record_type,
        "A" | "AAAA" | "CNAME" | "TXT" | "MX" | "NS" | "HTTPS" | "SRV"
    )
}

// ---------- Controller operations ----------

pub async fn fetch_proxies(core: &CoreManager) -> Result<MihomoProxiesView, String> {
    let endpoint = endpoint(core).await;
    let url = controller_url(&endpoint.base, "/proxies")?;
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: RawProxiesResponse = parse_json(response).await?;
    Ok(build_proxies_view(raw))
}

pub async fn fetch_rules(core: &CoreManager) -> Result<Vec<RuleItemView>, String> {
    let endpoint = endpoint(core).await;
    let url = controller_url(&endpoint.base, "/rules")?;
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: RawRulesResponse = parse_json(response).await?;
    Ok(build_rules_view(raw))
}

pub async fn fetch_rule_providers(
    core: &CoreManager,
) -> Result<Vec<RuleProviderSummaryView>, String> {
    let endpoint = endpoint(core).await;
    let url = controller_url(&endpoint.base, "/providers/rules")?;
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: RawRuleProvidersResponse = parse_json(response).await?;
    Ok(build_rule_providers_view(raw))
}

pub async fn select_proxy(
    core: &CoreManager,
    group_name: &str,
    node_name: &str,
) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let url = path_url(&endpoint.base, "/proxies", group_name, &[])?;
    let request = core
        .http_client
        .put(url)
        .json(&serde_json::json!({ "name": node_name }));
    send_checked(request, &endpoint.secret).await.map(|_| ())
}

fn node_delay_url(
    base: &str,
    node_name: &str,
    test_url: &str,
    timeout_ms: u64,
) -> Result<Url, String> {
    let mut url = path_url(base, "/proxies", node_name, &["delay"])?;
    url.query_pairs_mut()
        .append_pair("url", test_url)
        .append_pair("timeout", &timeout_ms.to_string());
    Ok(url)
}

/// Delay probe for a single node against an explicit target URL; returns the
/// measured RTT in milliseconds or a localized error string.
pub async fn test_node_delay_with_url(
    core: &CoreManager,
    node_name: &str,
    target_url: &str,
    timeout_ms: u64,
) -> Result<i64, String> {
    let endpoint = endpoint(core).await;
    let url = node_delay_url(&endpoint.base, node_name, target_url, timeout_ms)?;
    let http_timeout = Duration::from_millis(timeout_ms.saturating_add(2_000));
    let response =
        send_checked_with_timeout(core.http_client.get(url), &endpoint.secret, http_timeout)
            .await?;
    let payload: DelayResponse = parse_json(response).await?;
    if payload.delay > 0 {
        Ok(payload.delay)
    } else {
        Err(t!("core.diagnostics.probeTimeout"))
    }
}

/// Delay probe for a single node; failures resolve to `0` like a timeout.
pub async fn test_node_delay(core: &CoreManager, node_name: &str) -> i64 {
    let endpoint = endpoint(core).await;
    let Ok(mut url) = path_url(&endpoint.base, "/proxies", node_name, &["delay"]) else {
        return 0;
    };
    delay_query(&mut url, &endpoint.delay_test_url);
    let Ok(response) = apply_auth(core.http_client.get(url), &endpoint.secret)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
    else {
        return 0;
    };
    if !response.status().is_success() {
        return 0;
    }
    match response.json::<DelayResponse>().await {
        Ok(payload) if payload.delay > 0 => payload.delay,
        _ => 0,
    }
}

pub async fn test_group_delay(
    core: &CoreManager,
    group_name: &str,
) -> Result<HashMap<String, i64>, String> {
    let endpoint = endpoint(core).await;
    let mut url = path_url(&endpoint.base, "/group", group_name, &["delay"])?;
    delay_query(&mut url, &endpoint.delay_test_url);
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: HashMap<String, serde_json::Value> = parse_json(response).await?;
    Ok(raw
        .into_iter()
        .map(|(name, delay)| (name, delay.as_i64().unwrap_or(0)))
        .collect())
}

pub async fn fetch_proxy_providers(
    core: &CoreManager,
) -> Result<Vec<ProxyProviderSummaryView>, String> {
    let endpoint = endpoint(core).await;
    let url = controller_url(&endpoint.base, "/providers/proxies")?;
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: RawProxyProvidersResponse = parse_json(response).await?;
    Ok(build_proxy_providers_view(raw))
}

pub async fn update_proxy_provider(core: &CoreManager, name: &str) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let url = path_url(&endpoint.base, "/providers/proxies", name, &[])?;
    send_checked_with_timeout(
        core.http_client.put(url),
        &endpoint.secret,
        PROVIDER_TIMEOUT,
    )
    .await
    .map(|_| ())
}

pub async fn healthcheck_proxy_provider(core: &CoreManager, name: &str) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let mut url = path_url(&endpoint.base, "/providers/proxies", name, &["healthcheck"])?;
    delay_query(&mut url, &endpoint.delay_test_url);
    send_checked_with_timeout(
        core.http_client.get(url),
        &endpoint.secret,
        PROVIDER_TIMEOUT,
    )
    .await
    .map(|_| ())
}

pub async fn update_rule_provider(core: &CoreManager, name: &str) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let url = path_url(&endpoint.base, "/providers/rules", name, &[])?;
    send_checked_with_timeout(
        core.http_client.put(url),
        &endpoint.secret,
        PROVIDER_TIMEOUT,
    )
    .await
    .map(|_| ())
}

pub async fn unfix_proxy_group(core: &CoreManager, group_name: &str) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let url = path_url(&endpoint.base, "/proxies", group_name, &[])?;
    send_checked(core.http_client.delete(url), &endpoint.secret)
        .await
        .map(|_| ())
}

pub async fn flush_fakeip_cache(core: &CoreManager) -> Result<(), String> {
    if !core.status().await.core_running {
        return Err(t!("core.controller.coreNotRunning"));
    }
    let endpoint = endpoint(core).await;
    let url = controller_url(&endpoint.base, "/cache/fakeip/flush")?;
    send_checked(core.http_client.post(url), &endpoint.secret)
        .await
        .map(|_| ())
}

fn is_fake_ip_answer(runtime: &RuntimeDnsConfig, answers: &[DnsQueryAnswerView]) -> bool {
    if runtime.enhanced_mode.as_deref() != Some("fake-ip") {
        return false;
    }
    answers.iter().any(|ans| {
        ans.data.trim().parse::<IpAddr>().ok().is_some_and(|ip| {
            ip_in_cidr(ip, &runtime.fake_ip_range) || ip_in_cidr(ip, &runtime.fake_ip_range6)
        })
    })
}

pub async fn query_dns(
    core: &CoreManager,
    name: &str,
    record_type: Option<&str>,
) -> Result<DnsQueryResponseView, String> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty()
        || trimmed_name.len() > 253
        || trimmed_name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(t!("core.controller.invalidDnsQueryName"));
    }
    let rtype = record_type
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("A")
        .to_ascii_uppercase();
    if !is_valid_dns_record_type(&rtype) {
        return Err(t!("core.controller.invalidDnsRecordType", kind = rtype));
    }
    if !core.status().await.core_running {
        return Err(t!("core.controller.coreNotRunning"));
    }

    let endpoint = endpoint(core).await;
    let mut url = controller_url(&endpoint.base, "/dns/query")?;
    url.query_pairs_mut()
        .append_pair("name", trimmed_name)
        .append_pair("type", &rtype);
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: RawDnsQueryResponse = parse_json(response).await?;

    let runtime_dns = tokio::fs::read_to_string(&core.paths.runtime_yaml)
        .await
        .map(|yaml| RuntimeDnsConfig::parse(&yaml))
        .unwrap_or_default();
    let answers: Vec<DnsQueryAnswerView> = raw
        .answer
        .unwrap_or_default()
        .into_iter()
        .map(|ans| DnsQueryAnswerView {
            name: ans.name,
            record_type: ans.record_type,
            ttl: ans.ttl,
            data: ans.data,
        })
        .collect();
    let is_fake_ip = is_fake_ip_answer(&runtime_dns, &answers);

    Ok(DnsQueryResponseView {
        name: trimmed_name.to_string(),
        record_type: rtype,
        status: raw.status,
        is_fake_ip,
        answers,
    })
}

pub async fn close_connection(core: &CoreManager, id: &str) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let url = path_url(&endpoint.base, "/connections", id, &[])?;
    send_checked(core.http_client.delete(url), &endpoint.secret)
        .await
        .map(|_| ())
}

pub async fn close_all_connections(core: &CoreManager) -> Result<(), String> {
    let endpoint = endpoint(core).await;
    let url = controller_url(&endpoint.base, "/connections")?;
    send_checked(core.http_client.delete(url), &endpoint.secret)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_proxies_view_in_global_order_and_skips_global_group() {
        let raw: RawProxiesResponse = serde_json::from_str(
            r#"{
                "proxies": {
                    "GLOBAL": { "name": "GLOBAL", "type": "Selector", "all": ["PROXY", "DIRECT"], "now": "PROXY" },
                    "PROXY": { "name": "PROXY", "type": "Selector", "all": ["US-01", "HK-01"], "now": "US-01", "fixed": "US-01", "icon": "https://x/icon.png" },
                    "HK-01": { "name": "HK-01", "type": "Shadowsocks", "udp": true, "history": [{ "delay": 80 }, { "delay": 120 }] },
                    "US-01": { "name": "US-01", "type": "Shadowsocks", "udp": false },
                    "Auto": { "name": "Auto", "type": "URLTest", "all": ["US-01", "HK-01"] },
                    "Zeta": { "name": "Zeta", "type": "Selector", "all": [] },
                    "Alpha": { "name": "Alpha", "type": "Selector", "all": [] }
                }
            }"#,
        )
        .unwrap();
        let view = build_proxies_view(raw);
        let names: Vec<&str> = view.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["PROXY", "Auto", "Zeta", "Alpha"]);
        assert_eq!(view.groups[0].now, "US-01");
        assert_eq!(view.groups[0].fixed.as_deref(), Some("US-01"));
        assert_eq!(view.groups[1].now, "US-01");
        assert_eq!(view.nodes["HK-01"].delay, Some(120));
        assert_eq!(view.nodes["US-01"].delay, None);
        assert!(view.nodes["HK-01"].udp);
        // GLOBAL is exposed as a node (like Mihomo's payload) but never as a group.
        assert!(view.nodes.contains_key("GLOBAL"));
        assert!(!names.contains(&"GLOBAL"));
        let global = view
            .global_group
            .as_ref()
            .expect("raw GLOBAL is exposed separately for route resolution");
        assert_eq!(global.name, "GLOBAL");
        assert_eq!(global.group_type, "Selector");
        assert_eq!(global.now, "PROXY");
        assert_eq!(global.all, vec!["PROXY", "DIRECT"]);
        assert!(!names.contains(&global.name.as_str()));
    }

    #[test]
    fn escapes_path_segments_and_builds_delay_query() {
        let mut url = path_url(
            "http://127.0.0.1:9097",
            "/proxies",
            "HK 01/edge#frag",
            &["delay"],
        )
        .unwrap();
        assert_eq!(url.path(), "/proxies/HK%2001%2Fedge%23frag/delay");
        delay_query(&mut url, DEFAULT_DELAY_TEST_URL);
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(
            query.get("url").map(String::as_str),
            Some(DEFAULT_DELAY_TEST_URL)
        );
        assert_eq!(
            query.get("timeout").map(String::as_str),
            Some(DEFAULT_DELAY_TIMEOUT_MS)
        );

        assert!(path_url("http://127.0.0.1:9097", "/proxies", "", &[]).is_err());
        assert!(path_url("http://127.0.0.1:9097", "/proxies", ".", &[]).is_err());
        assert!(path_url("http://127.0.0.1:9097", "/proxies", "..", &[]).is_err());
    }

    #[test]
    fn builds_rules_and_provider_views() {
        let rules: RawRulesResponse = serde_json::from_str(
            r#"{
                "rules": [
                    { "type": "DomainSuffix", "payload": "example.com", "proxy": "PROXY", "size": -1 },
                    { "type": "MATCH", "payload": "", "proxy": "DIRECT", "extra": { "hitCount": 3, "hitAt": "2026-01-01T00:00:00Z" } }
                ]
            }"#,
        )
        .unwrap();
        let rules = build_rules_view(rules);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].id, 1);
        assert_eq!(rules[0].rule_type, "DomainSuffix");
        assert_eq!(rules[0].size, Some(-1));
        assert_eq!(rules[1].id, 2);
        assert_eq!(
            rules[1].extra.as_ref().and_then(|extra| extra.hit_count),
            Some(3)
        );

        let providers: RawRuleProvidersResponse = serde_json::from_str(
            r#"{
                "providers": {
                    "geo": { "behavior": "domain", "format": "mrs", "ruleCount": 42, "type": "RuleSet", "vehicleType": "HTTP", "updatedAt": "2026-01-02T03:04:05Z", "payload": ["a.com"] },
                    "inline": { "behavior": "", "ruleCount": 0 }
                }
            }"#,
        )
        .unwrap();
        let providers = build_rule_providers_view(providers);
        let geo = providers.iter().find(|p| p.name == "geo").unwrap();
        assert_eq!(geo.rule_count, 42);
        assert_eq!(geo.provider_type, "RuleSet");
        assert_eq!(geo.updated_at, Some(1_767_323_045_000));
        assert_eq!(geo.payload.as_deref(), Some(&["a.com".to_string()][..]));
        let inline = providers.iter().find(|p| p.name == "inline").unwrap();
        assert_eq!(inline.behavior, "—");
        assert_eq!(inline.updated_at, None);
    }

    #[test]
    fn rule_provider_payload_preview_is_bounded_at_deserialization() {
        let entries: Vec<String> = (0..10_000)
            .map(|index| format!("DOMAIN,r{index}.example"))
            .collect();
        let payload = serde_json::json!({
            "providers": {
                "huge": {
                    "behavior": "domain",
                    "format": "yaml",
                    "ruleCount": 10_000,
                    "type": "RuleSet",
                    "payload": entries
                }
            }
        });
        let raw: RawRuleProvidersResponse = serde_json::from_value(payload).unwrap();
        let providers = build_rule_providers_view(raw);
        let huge = providers.iter().find(|p| p.name == "huge").unwrap();
        assert_eq!(huge.rule_count, 10_000);
        let preview = huge.payload.as_ref().expect("payload preview present");
        assert_eq!(preview.len(), MAX_RULE_PROVIDER_PAYLOAD_PREVIEW);
        assert_eq!(
            preview.first().map(String::as_str),
            Some("DOMAIN,r0.example")
        );
        assert_eq!(
            preview.last().map(String::as_str),
            Some("DOMAIN,r499.example")
        );
    }

    #[test]
    fn builds_proxy_providers_view_and_filters_compatible() {
        let raw: RawProxyProvidersResponse = serde_json::from_str(
            r#"{
                "providers": {
                    "default": { "name": "default", "type": "Proxy", "vehicleType": "Compatible", "proxies": [{}] },
                    "airport": {
                        "name": "airport",
                        "type": "Proxy",
                        "vehicleType": "HTTP",
                        "proxies": [{}, {}],
                        "updatedAt": "2026-01-02T03:04:05Z",
                        "subscriptionInfo": { "Upload": 100, "Download": 200, "Total": 1000, "Expire": 1790000000 }
                    }
                }
            }"#,
        )
        .unwrap();
        let view = build_proxy_providers_view(raw);
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].name, "airport");
        assert_eq!(view[0].vehicle_type, "HTTP");
        assert_eq!(view[0].proxy_count, 2);
        assert_eq!(view[0].updated_at, Some(1_767_323_045_000));
        let info = view[0].subscription_info.as_ref().unwrap();
        assert_eq!(info.upload, 100);
        assert_eq!(info.download, 200);
        assert_eq!(info.total, 1000);
        assert_eq!(info.expire, Some(1_790_000_000_000));
    }

    #[test]
    fn detects_fake_ip_cidr_membership() {
        assert!(ip_in_cidr("198.18.0.42".parse().unwrap(), "198.18.0.1/16"));
        assert!(!ip_in_cidr("1.1.1.1".parse().unwrap(), "198.18.0.1/16"));
        assert!(ip_in_cidr(
            "fd7a:115c:a1e0::1".parse().unwrap(),
            "fd7a:115c:a1e0::/48"
        ));
        assert!(!ip_in_cidr(
            "2001:4860:4860::8888".parse().unwrap(),
            "fd7a:115c:a1e0::/48"
        ));

        let fake_ip_cfg = RuntimeDnsConfig::parse(
            "dns:\n  enable: true\n  enhanced-mode: fake-ip\n  fake-ip-range6: fc00::/18\n",
        );
        let redir_cfg = RuntimeDnsConfig::parse(
            "dns:\n  enable: true\n  enhanced-mode: redir-host\n  fake-ip-range6: fc00::/18\n",
        );
        let v6_ans = vec![DnsQueryAnswerView {
            name: "example.com.".into(),
            record_type: 28,
            ttl: 1,
            data: "fc00::42".into(),
        }];
        assert!(is_fake_ip_answer(&fake_ip_cfg, &v6_ans));
        assert!(!is_fake_ip_answer(&redir_cfg, &v6_ans));
    }

    #[tokio::test]
    async fn delete_proxy_unfixes_url_test_group_on_bundled_mihomo() {
        use std::path::PathBuf;
        use std::process::{Command, Stdio};

        let bin = crate::core::paths::discover_mihomo_binary(None).or_else(|| {
            let candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("binaries")
                .join(format!(
                    "mihomo-{}-{}",
                    std::env::consts::ARCH.replace("arm64", "aarch64"),
                    match std::env::consts::OS {
                        "macos" => "apple-darwin",
                        "linux" => "unknown-linux-gnu",
                        "windows" => "pc-windows-msvc.exe",
                        other => other,
                    }
                ));
            candidate.is_file().then_some(candidate)
        });
        let Some(bin) = bin else {
            if std::env::var_os("REQUIRE_MIHOMO_TESTS").is_some() {
                panic!("REQUIRE_MIHOMO_TESTS is set but no mihomo binary was found");
            }
            return;
        };

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ctrl_port = listener.local_addr().unwrap().port();
        drop(listener);
        let mixed_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mixed_port = mixed_listener.local_addr().unwrap().port();
        drop(mixed_listener);

        let dir = std::env::temp_dir().join(format!(
            "vanta-unfix-contract-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.yaml");
        let secret = "test-secret";
        std::fs::write(
            &cfg,
            format!(
                r#"mixed-port: {mixed_port}
external-controller: 127.0.0.1:{ctrl_port}
secret: {secret}
mode: rule
proxies: []
proxy-groups:
  - name: AUTO
    type: url-test
    url: https://www.gstatic.com/generate_204
    interval: 600
    proxies:
      - DIRECT
      - REJECT
rules:
  - MATCH,AUTO
"#
            ),
        )
        .unwrap();

        let mut child = Command::new(&bin)
            .arg("-d")
            .arg(&dir)
            .arg("-f")
            .arg(&cfg)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let base = format!("http://127.0.0.1:{ctrl_port}");
        let mut ready = false;
        for _ in 0..30 {
            if let Ok(Some(status)) = child.try_wait() {
                let output = child.wait_with_output().unwrap();
                panic!(
                    "mihomo exited early ({status}): stdout={} stderr={}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            if client
                .get(format!("{base}/proxies"))
                .bearer_auth(secret)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "mihomo controller did not become ready");

        let fix_resp = client
            .put(format!("{base}/proxies/AUTO"))
            .bearer_auth(secret)
            .json(&serde_json::json!({ "name": "REJECT" }))
            .send()
            .await
            .unwrap();
        assert!(fix_resp.status().is_success());

        let before: serde_json::Value = client
            .get(format!("{base}/proxies/AUTO"))
            .bearer_auth(secret)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(before.get("fixed").and_then(|v| v.as_str()), Some("REJECT"));

        let unfix_resp = client
            .delete(format!("{base}/proxies/AUTO"))
            .bearer_auth(secret)
            .send()
            .await
            .unwrap();
        assert!(unfix_resp.status().is_success());

        let after: serde_json::Value = client
            .get(format!("{base}/proxies/AUTO"))
            .bearer_auth(secret)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            after
                .get("fixed")
                .and_then(|v| v.as_str())
                .is_none_or(str::is_empty),
            "expected fixed to be cleared after DELETE /proxies/AUTO, got {after}"
        );

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn node_delay_url_encodes_node_name_and_target_url() {
        let url = node_delay_url(
            "http://127.0.0.1:9090",
            "🇭🇰 HK / 01",
            "https://example.com/path?a=1&b=2",
            5000,
        )
        .unwrap();
        let as_str = url.as_str();
        assert!(as_str.contains("/proxies/"));
        assert!(as_str.contains("/delay?"));
        let pairs: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(
            pairs.get("url").map(String::as_str),
            Some("https://example.com/path?a=1&b=2")
        );
        assert_eq!(pairs.get("timeout").map(String::as_str), Some("5000"));
        assert!(url.path().ends_with("/delay"));
        assert!(url.path().contains("%2F"));
    }
}
