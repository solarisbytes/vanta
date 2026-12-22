//! Best-effort local rule matcher for explaining which rule would match a
//! domain or IP. Rules that cannot be evaluated locally (GEOIP/GEOSITE/
//! RULE-SET/PROCESS-*/logical rules) are skipped and reported so the UI can
//! mark the result as approximate.

use crate::core::models::{PlannedRule, RuleTestMatch, RuleTestResult};
use std::net::IpAddr;

pub(crate) fn split_top_level(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (index, ch) in line.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                parts.push(line[start..index].trim().to_string());
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(line[start..].trim().to_string());
    parts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Network {
    Tcp,
    Udp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TestInput {
    host: String,
    ip: Option<IpAddr>,
    port: Option<u16>,
    network: Option<Network>,
}

fn network_from_scheme(scheme: &str) -> Option<Network> {
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" | "ws" | "wss" => Some(Network::Tcp),
        "udp" | "quic" => Some(Network::Udp),
        _ => None,
    }
}

fn normalize_host(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn parse_port(raw: &str) -> Option<u16> {
    raw.trim().parse::<u16>().ok()
}

fn normalize_input(raw: &str) -> TestInput {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.find("://") {
        if let Ok(url) = url::Url::parse(trimmed) {
            if let Some(host) = url.host_str() {
                let host = normalize_host(host);
                let ip = host.parse::<IpAddr>().ok();
                return TestInput {
                    host,
                    ip,
                    port: url.port_or_known_default(),
                    network: network_from_scheme(url.scheme()),
                };
            }
        }
        // Fall back to parsing the authority after `://` when the URL is not
        // strictly valid (the old behavior kept working for sloppy inputs).
        let candidate = &trimmed[pos + 3..];
        return parse_authority(candidate);
    }
    parse_authority(trimmed)
}

fn parse_authority(raw: &str) -> TestInput {
    // Strip path/query/fragment; bare inputs occasionally carry them too.
    let without_path = raw.split(['/', '?', '#']).next().unwrap_or(raw).trim();
    let (host, port) = if let Some(rest) = without_path.strip_prefix('[') {
        // Bracketed IPv6 literal with an optional `:port`.
        if let Some((host, after)) = rest.split_once(']') {
            let port = after.strip_prefix(':').and_then(|value| parse_port(value));
            (host.to_string(), port)
        } else {
            (without_path.to_string(), None)
        }
    } else if let Ok(ip) = without_path.parse::<IpAddr>() {
        // A bare IPv6 address contains ':' characters and must not be split.
        (ip.to_string(), None)
    } else if let Some((host, port_text)) = without_path.rsplit_once(':') {
        if !host.contains(':') && !port_text.is_empty() {
            match parse_port(port_text) {
                Some(port) => (host.to_string(), Some(port)),
                None => (without_path.to_string(), None),
            }
        } else {
            (without_path.to_string(), None)
        }
    } else {
        (without_path.to_string(), None)
    };

    let host = normalize_host(&host);
    let ip = host.parse::<IpAddr>().ok();
    TestInput {
        host,
        ip,
        port,
        network: None,
    }
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut match_index) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_index = ti;
            pi += 1;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            match_index += 1;
            ti = match_index;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn ip_in_cidr(ip: IpAddr, cidr: &str, require_v6: bool) -> Option<bool> {
    let (addr, prefix) = cidr.split_once('/')?;
    let prefix: u32 = prefix.trim().parse().ok()?;
    let network: IpAddr = addr.trim().parse().ok()?;
    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(net)) if !require_v6 && prefix <= 32 => {
            if prefix == 0 {
                return Some(true);
            }
            let mask = u32::MAX << (32 - prefix);
            Some((u32::from(ip) & mask) == (u32::from(net) & mask))
        }
        (IpAddr::V6(ip), IpAddr::V6(net)) if require_v6 && prefix <= 128 => {
            if prefix == 0 {
                return Some(true);
            }
            let mask = u128::MAX << (128 - prefix);
            Some((u128::from(ip) & mask) == (u128::from(net) & mask))
        }
        (IpAddr::V4(_), IpAddr::V4(_)) | (IpAddr::V6(_), IpAddr::V6(_)) => Some(false),
        _ => Some(false),
    }
}

fn parse_port_predicate(payload: &str, port: u16) -> Option<bool> {
    let payload = payload.trim();
    if let Some((start, end)) = payload.split_once('-') {
        let start = start.trim().parse::<u16>().ok()?;
        let end = end.trim().parse::<u16>().ok()?;
        if start > end {
            return None;
        }
        Some((start..=end).contains(&port))
    } else {
        payload.parse::<u16>().ok().map(|expected| expected == port)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleOutcome {
    Match,
    NoMatch,
    /// The rule's predicate depends on information the local input does not
    /// carry (DNS resolution, destination port, network, process, ...).
    Unknown,
}

fn eval_leaf(rule_type: &str, payload: &str, options: &[String], input: &TestInput) -> RuleOutcome {
    let payload = payload.trim();
    let outcome = |value: Option<bool>| match value {
        Some(true) => RuleOutcome::Match,
        Some(false) => RuleOutcome::NoMatch,
        None => RuleOutcome::Unknown,
    };
    match rule_type {
        "DOMAIN" => outcome(Some(input.host.eq_ignore_ascii_case(payload))),
        "DOMAIN-SUFFIX" => {
            let suffix = payload.trim_start_matches('.').to_ascii_lowercase();
            outcome(Some(
                input.host == suffix || input.host.ends_with(&format!(".{suffix}")),
            ))
        }
        "DOMAIN-KEYWORD" => outcome(Some(input.host.contains(&payload.to_ascii_lowercase()))),
        "DOMAIN-WILDCARD" => outcome(Some(wildcard_match(
            &payload.to_ascii_lowercase(),
            &input.host,
        ))),
        "IP-CIDR" | "IP-CIDR6" => {
            let require_v6 = rule_type == "IP-CIDR6";
            match input.ip {
                Some(ip) => outcome(ip_in_cidr(ip, payload, require_v6)),
                None => {
                    let no_resolve = options
                        .iter()
                        .any(|option| option.trim().eq_ignore_ascii_case("no-resolve"));
                    if no_resolve {
                        // A domain never matches an IP rule with `no-resolve`:
                        // Mihomo does not resolve the hostname for this rule.
                        RuleOutcome::NoMatch
                    } else {
                        // Mihomo resolves the domain before evaluating this rule;
                        // without a resolver result we cannot claim a false match.
                        RuleOutcome::Unknown
                    }
                }
            }
        }
        "DST-PORT" => match input.port {
            Some(port) => outcome(parse_port_predicate(payload, port)),
            None => RuleOutcome::Unknown,
        },
        "SRC-PORT" => RuleOutcome::Unknown,
        "NETWORK" => {
            let expected = if payload.eq_ignore_ascii_case("tcp") {
                Some(Network::Tcp)
            } else if payload.eq_ignore_ascii_case("udp") {
                Some(Network::Udp)
            } else {
                None
            };
            match (expected, input.network) {
                (Some(expected), Some(actual)) => outcome(Some(expected == actual)),
                _ => RuleOutcome::Unknown,
            }
        }
        _ => RuleOutcome::Unknown,
    }
}

fn strip_outer_parens(expr: &str) -> &str {
    let trimmed = expr.trim();
    if !trimmed.starts_with('(') || !trimmed.ends_with(')') {
        return trimmed;
    }
    let mut depth = 0usize;
    for (index, ch) in trimmed.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return if index + 1 == trimmed.len() {
                        &trimmed[1..trimmed.len() - 1]
                    } else {
                        trimmed
                    };
                }
            }
            _ => {}
        }
    }
    trimmed
}

fn eval_parts(parts: &[String], input: &TestInput, depth: usize) -> RuleOutcome {
    if depth > 16 {
        return RuleOutcome::Unknown;
    }
    let raw_type = parts
        .first()
        .map(|part| part.trim().to_ascii_uppercase())
        .unwrap_or_default();
    match raw_type.as_str() {
        "AND" | "OR" | "NOT" => {
            let Some(payload) = parts.get(1) else {
                return RuleOutcome::Unknown;
            };
            let inner = strip_outer_parens(payload);
            let sub_expressions: Vec<String> = split_top_level(inner)
                .into_iter()
                .filter(|part| !part.trim().is_empty())
                .collect();
            if sub_expressions.is_empty() {
                return RuleOutcome::Unknown;
            }
            let outcomes: Vec<RuleOutcome> = sub_expressions
                .iter()
                .map(|sub| {
                    let unwrapped = strip_outer_parens(sub);
                    let child_parts = split_top_level(unwrapped);
                    eval_parts(&child_parts, input, depth + 1)
                })
                .collect();
            match raw_type.as_str() {
                "AND" => {
                    if outcomes.contains(&RuleOutcome::NoMatch) {
                        RuleOutcome::NoMatch
                    } else if outcomes
                        .iter()
                        .all(|outcome| *outcome == RuleOutcome::Match)
                    {
                        RuleOutcome::Match
                    } else {
                        RuleOutcome::Unknown
                    }
                }
                "OR" => {
                    if outcomes.contains(&RuleOutcome::Match) {
                        RuleOutcome::Match
                    } else if outcomes
                        .iter()
                        .all(|outcome| *outcome == RuleOutcome::NoMatch)
                    {
                        RuleOutcome::NoMatch
                    } else {
                        RuleOutcome::Unknown
                    }
                }
                "NOT" => {
                    if outcomes.len() != 1 {
                        RuleOutcome::Unknown
                    } else {
                        match outcomes[0] {
                            RuleOutcome::Match => RuleOutcome::NoMatch,
                            RuleOutcome::NoMatch => RuleOutcome::Match,
                            RuleOutcome::Unknown => RuleOutcome::Unknown,
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        "" => RuleOutcome::Unknown,
        _ => {
            let payload = parts.get(1).map(String::as_str).unwrap_or("");
            let options = if parts.len() > 2 { &parts[2..] } else { &[] };
            eval_leaf(&raw_type, payload, options, input)
        }
    }
}

const SUPPORTED_RULE_TYPES: &[&str] = &[
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-WILDCARD",
    "IP-CIDR",
    "IP-CIDR6",
    "MATCH",
    "FINAL",
];

pub fn evaluate(planned: &[PlannedRule], input: &str) -> RuleTestResult {
    let normalized = normalize_input(input);
    let kind = if normalized.ip.is_some() {
        "ip"
    } else {
        "domain"
    }
    .to_string();
    let mut unsupported_before = 0usize;
    let mut unsupported_total = 0usize;
    let mut matched: Option<RuleTestMatch> = None;

    for (index, rule) in planned.iter().enumerate() {
        let line = rule.line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts = split_top_level(line);
        let raw_type = parts
            .first()
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_default();
        let is_match_all = raw_type == "MATCH" || raw_type == "FINAL";
        let (payload, target) = if is_match_all {
            (String::new(), parts.get(1).cloned().unwrap_or_default())
        } else {
            (
                parts.get(1).cloned().unwrap_or_default(),
                parts.get(2).cloned().unwrap_or_default(),
            )
        };

        if is_match_all {
            matched = Some(RuleTestMatch {
                position: index + 1,
                rule_id: rule.id.clone(),
                line: line.to_string(),
                source: rule.source,
                rule_type: raw_type,
                payload,
                target,
            });
            break;
        }

        let outcome = if SUPPORTED_RULE_TYPES.contains(&raw_type.as_str()) {
            let options = if parts.len() > 2 { &parts[2..] } else { &[] };
            eval_leaf(&raw_type, &payload, options, &normalized)
        } else {
            // Logical and other rules go through the same three-valued
            // evaluator. Guard rules are not blanket-exempt: a port/network
            // predicate constrains real traffic even when this test input did
            // not include that dimension.
            eval_parts(&parts, &normalized, 0)
        };
        match outcome {
            RuleOutcome::Match => {
                matched = Some(RuleTestMatch {
                    position: index + 1,
                    rule_id: rule.id.clone(),
                    line: line.to_string(),
                    source: rule.source,
                    rule_type: raw_type,
                    payload,
                    target,
                });
                break;
            }
            RuleOutcome::NoMatch => {}
            RuleOutcome::Unknown => {
                unsupported_before += 1;
                unsupported_total += 1;
            }
        }
    }

    let approximate = unsupported_before > 0 || (matched.is_none() && unsupported_total > 0);
    RuleTestResult {
        input: input.trim().to_string(),
        kind,
        matched,
        skipped_unsupported: unsupported_total,
        approximate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::RuleSource;

    fn rule(id: &str, line: &str) -> PlannedRule {
        PlannedRule {
            id: id.to_string(),
            line: line.to_string(),
            source: RuleSource::Profile,
            source_profile_id: None,
            source_profile_name: None,
            rewritten_from: None,
        }
    }

    #[test]
    fn matches_domain_suffix_and_prefers_earlier_rule() {
        let planned = vec![
            rule("r1", "DOMAIN-SUFFIX,example.com,PROXY"),
            rule("r2", "DOMAIN,api.example.com,DIRECT"),
            rule("r3", "MATCH,PROXY"),
        ];
        let result = evaluate(&planned, "https://api.example.com/v1");
        let matched = result.matched.expect("should match");
        assert_eq!(matched.position, 1);
        assert_eq!(matched.target, "PROXY");
        assert!(!result.approximate);
    }

    #[test]
    fn matches_ip_cidr_and_falls_back_to_match() {
        let planned = vec![
            rule("r1", "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"),
            rule("r2", "MATCH,PROXY"),
        ];
        let result = evaluate(&planned, "10.2.3.4");
        let matched = result.matched.expect("should match");
        assert_eq!(matched.position, 1);
        assert_eq!(matched.target, "DIRECT");

        let fallback = evaluate(&planned, "203.0.113.9");
        assert_eq!(fallback.matched.expect("match").position, 2);
    }

    #[test]
    fn ip_rules_do_not_mark_domain_tests_as_unsupported() {
        let planned = vec![
            rule("r1", "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"),
            rule("r2", "DOMAIN-SUFFIX,example.com,PROXY"),
            rule("r3", "MATCH,DIRECT"),
        ];
        let result = evaluate(&planned, "www.example.com");
        assert_eq!(result.matched.expect("match").position, 2);
        assert!(!result.approximate);
        assert_eq!(result.skipped_unsupported, 0);
    }

    #[test]
    fn unsupported_rules_mark_result_approximate() {
        let planned = vec![
            rule("r1", "GEOIP,CN,DIRECT"),
            rule("r2", "DOMAIN-SUFFIX,example.com,PROXY"),
            rule("r3", "MATCH,DIRECT"),
        ];
        let result = evaluate(&planned, "www.example.com");
        assert_eq!(result.matched.expect("match").position, 2);
        assert!(result.approximate);
        assert_eq!(result.skipped_unsupported, 1);
    }
    #[test]
    fn guard_network_rules_do_not_mark_local_results_as_approximate() {
        let planned = vec![
            PlannedRule {
                id: "guard:0".into(),
                line: "DST-PORT,853,REJECT".into(),
                source: RuleSource::Guard,
                source_profile_id: None,
                source_profile_name: None,
                rewritten_from: None,
            },
            PlannedRule {
                id: "guard:1".into(),
                line: "AND,((NETWORK,UDP),(DST-PORT,443)),REJECT".into(),
                source: RuleSource::Guard,
                source_profile_id: None,
                source_profile_name: None,
                rewritten_from: None,
            },
            PlannedRule {
                id: "guard:9".into(),
                line: "DOMAIN-SUFFIX,dns.google,REJECT".into(),
                source: RuleSource::Guard,
                source_profile_id: None,
                source_profile_name: None,
                rewritten_from: None,
            },
            PlannedRule {
                id: "custom:r1".into(),
                line: "DOMAIN-SUFFIX,example.com,PROXY".into(),
                source: RuleSource::Custom,
                source_profile_id: None,
                source_profile_name: None,
                rewritten_from: None,
            },
        ];
        // A URL fixes both destination port and transport, so all three guard
        // predicates above are evaluable and definitively false. This is the
        // legitimate version of "irrelevant guard" (not a blanket guard skip).
        let result = evaluate(&planned, "https://www.example.com/");
        let matched = result.matched.expect("should match custom rule");
        assert_eq!(matched.position, 4);
        assert_eq!(matched.source, RuleSource::Custom);
        assert!(!result.approximate);
        assert_eq!(result.skipped_unsupported, 0);

        // A supported guard rule still participates and can win.
        let blocked = evaluate(&planned, "https://dns.google/");
        let matched = blocked.matched.expect("guard rule should match");
        assert_eq!(matched.position, 3);
        assert_eq!(matched.source, RuleSource::Guard);
    }

    #[test]
    fn guard_network_rules_without_port_or_network_are_not_exact() {
        let planned = vec![
            PlannedRule {
                id: "guard:0".into(),
                line: "DST-PORT,853,REJECT".into(),
                source: RuleSource::Guard,
                source_profile_id: None,
                source_profile_name: None,
                rewritten_from: None,
            },
            rule("r1", "DOMAIN-SUFFIX,example.com,PROXY"),
        ];
        let result = evaluate(&planned, "www.example.com");
        assert_eq!(result.matched.expect("match").position, 2);
        assert!(
            result.approximate,
            "a bare domain does not carry a destination port, so the guard may match"
        );
        assert_eq!(result.skipped_unsupported, 1);

        let blocked = evaluate(&planned, "https://example.com:853/");
        let matched = blocked.matched.expect("guard matches the explicit port");
        assert_eq!(matched.position, 1);
        assert_eq!(matched.target, "REJECT");
        assert!(!blocked.approximate);
    }

    #[test]
    fn domain_through_ip_cidr_without_no_resolve_is_not_definitive_false() {
        let planned = vec![
            rule("r1", "IP-CIDR,10.0.0.0/8,DIRECT"),
            rule("r2", "DOMAIN-SUFFIX,example.com,PROXY"),
            rule("r3", "MATCH,DIRECT"),
        ];
        let result = evaluate(&planned, "www.example.com");
        assert_eq!(
            result.matched.expect("later domain rule matches").position,
            2
        );
        assert!(
            result.approximate,
            "the kernel may resolve www.example.com into 10.0.0.0/8 before the domain rule"
        );
        assert!(result.skipped_unsupported >= 1);

        // With `no-resolve` the IP rule definitively cannot match a domain.
        let no_resolve = vec![
            rule("r1", "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"),
            rule("r2", "DOMAIN-SUFFIX,example.com,PROXY"),
        ];
        let result = evaluate(&no_resolve, "www.example.com");
        assert_eq!(result.matched.expect("domain rule matches").position, 2);
        assert!(!result.approximate);
        assert_eq!(result.skipped_unsupported, 0);

        // The same applies to IP-CIDR6.
        let v6 = vec![
            rule("r1", "IP-CIDR6,2001:db8::/32,DIRECT"),
            rule("r2", "DOMAIN-SUFFIX,example.com,PROXY"),
        ];
        let result = evaluate(&v6, "www.example.com");
        assert!(result.approximate);
    }

    #[test]
    fn dst_port_guard_before_later_rule_is_evaluated_from_url_port() {
        let guard = PlannedRule {
            id: "guard:0".into(),
            line: "DST-PORT,853,REJECT".into(),
            source: RuleSource::Guard,
            source_profile_id: None,
            source_profile_name: None,
            rewritten_from: None,
        };
        let planned = vec![guard, rule("r1", "DOMAIN-SUFFIX,example.com,PROXY")];

        // Matching guard wins; the later domain rule must not be reported exact.
        let blocked = evaluate(&planned, "https://example.com:853/path");
        let matched = blocked.matched.expect("guard matches");
        assert_eq!(matched.position, 1);
        assert_eq!(matched.target, "REJECT");
        assert!(!blocked.approximate);

        // A different known port makes the guard definitively false.
        let allowed = evaluate(&planned, "https://example.com:8443/");
        assert_eq!(allowed.matched.expect("domain rule matches").position, 2);
        assert!(!allowed.approximate);
    }

    #[test]
    fn network_guard_is_tri_state_and_handles_url_default_port() {
        let guard = PlannedRule {
            id: "guard:0".into(),
            line: "NETWORK,UDP,REJECT".into(),
            source: RuleSource::Guard,
            source_profile_id: None,
            source_profile_name: None,
            rewritten_from: None,
        };
        let planned = vec![guard.clone(), rule("r1", "DOMAIN,example.com,PROXY")];
        let allowed = evaluate(&planned, "https://example.com/");
        assert_eq!(allowed.matched.expect("domain rule").position, 2);
        assert!(!allowed.approximate);

        let bare = evaluate(&planned, "example.com");
        assert_eq!(bare.matched.expect("domain rule").position, 2);
        assert!(bare.approximate);
        assert_eq!(bare.skipped_unsupported, 1);
    }

    #[test]
    fn logical_guard_is_false_when_known_dimensions_miss() {
        let planned = vec![
            PlannedRule {
                id: "guard:0".into(),
                line: "AND,((NETWORK,UDP),(DST-PORT,443)),REJECT".into(),
                source: RuleSource::Guard,
                source_profile_id: None,
                source_profile_name: None,
                rewritten_from: None,
            },
            rule("r1", "DOMAIN-SUFFIX,example.com,PROXY"),
        ];
        let result = evaluate(&planned, "https://example.com/");
        assert_eq!(result.matched.expect("domain rule").position, 2);
        assert!(!result.approximate);

        let unknown = evaluate(&planned, "example.com");
        assert!(unknown.approximate);
        assert_eq!(unknown.skipped_unsupported, 1);
    }
}
