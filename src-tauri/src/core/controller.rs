//! Mihomo controller HTTP client.
//!
//! All webview-facing controller operations go through these functions so the
//! controller secret never leaves the Rust side.

use crate::core::manager::CoreManager;
use crate::core::models::{
    MihomoProxiesView, ProxyGroupView, ProxyNodeView, RuleHitExtraView, RuleItemView,
    RuleProviderSummaryView,
};
use crate::t;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;
use url::Url;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_DELAY_URL: &str = "https://www.gstatic.com/generate_204";
const DEFAULT_DELAY_TIMEOUT_MS: &str = "5000";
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
}

async fn endpoint(core: &CoreManager) -> Endpoint {
    let settings = core.settings.lock().await;
    Endpoint {
        base: format!("http://127.0.0.1:{}", settings.controller_port),
        secret: settings.controller_secret.clone(),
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

fn delay_query(url: &mut Url) {
    url.query_pairs_mut()
        .append_pair("url", DEFAULT_DELAY_URL)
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

async fn send_checked(
    request: reqwest::RequestBuilder,
    secret: &str,
) -> Result<reqwest::Response, String> {
    let response = apply_auth(request, secret)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(send_error)?;
    ensure_success(response).await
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
    payload: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct DelayResponse {
    #[serde(default)]
    delay: i64,
}

// ---------- Pure transformations ----------

fn build_proxies_view(raw: RawProxiesResponse) -> MihomoProxiesView {
    let global_order = raw
        .proxies
        .0
        .iter()
        .find(|(key, _)| key == "GLOBAL")
        .and_then(|(_, group)| group.all.clone())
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

    MihomoProxiesView { groups, nodes }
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
                payload: provider.payload,
            }
        })
        .collect()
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

/// Delay probe for a single node; failures resolve to `0` like a timeout.
pub async fn test_node_delay(core: &CoreManager, node_name: &str) -> i64 {
    let endpoint = endpoint(core).await;
    let Ok(mut url) = path_url(&endpoint.base, "/proxies", node_name, &["delay"]) else {
        return 0;
    };
    delay_query(&mut url);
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
    delay_query(&mut url);
    let response = send_checked(core.http_client.get(url), &endpoint.secret).await?;
    let raw: HashMap<String, serde_json::Value> = parse_json(response).await?;
    Ok(raw
        .into_iter()
        .map(|(name, delay)| (name, delay.as_i64().unwrap_or(0)))
        .collect())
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
        delay_query(&mut url);
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(
            query.get("url").map(String::as_str),
            Some(DEFAULT_DELAY_URL)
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
}
