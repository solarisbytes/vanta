//! Best-effort local rule matcher for explaining which rule would match a
//! domain or IP. Rules that cannot be evaluated locally (GEOIP/GEOSITE/
//! RULE-SET/PROCESS-*/logical rules) are skipped and reported so the UI can
//! mark the result as approximate.

use crate::core::models::{PlannedRule, RuleSource, RuleTestMatch, RuleTestResult};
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

fn normalize_input(raw: &str) -> (String, Option<IpAddr>) {
    let trimmed = raw.trim();
    let candidate = if let Some(pos) = trimmed.find("://") {
        url::Url::parse(trimmed)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_else(|| trimmed[pos + 3..].to_string())
    } else {
        trimmed.split('/').next().unwrap_or(trimmed).to_string()
    };

    let host = if candidate.starts_with('[') {
        candidate
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap_or("")
            .to_string()
    } else if let Ok(ip) = candidate.parse::<IpAddr>() {
        ip.to_string()
    } else if let Some((host, _port)) = candidate.rsplit_once(':') {
        // Only treat the suffix as a port when it is numeric.
        if _port.chars().all(|c| c.is_ascii_digit()) && !host.contains(':') {
            host.to_string()
        } else {
            candidate.clone()
        }
    } else {
        candidate.clone()
    };

    let host = host.trim_end_matches('.').to_string();
    let ip = host.parse::<IpAddr>().ok();
    (host.to_ascii_lowercase(), ip)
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

fn rule_matches(rule_type: &str, payload: &str, host: &str, ip: Option<IpAddr>) -> Option<bool> {
    let payload = payload.trim();
    match rule_type {
        "DOMAIN" => Some(host.eq_ignore_ascii_case(payload)),
        "DOMAIN-SUFFIX" => {
            let suffix = payload.trim_start_matches('.').to_ascii_lowercase();
            Some(host == suffix || host.ends_with(&format!(".{suffix}")))
        }
        "DOMAIN-KEYWORD" => Some(host.contains(&payload.to_ascii_lowercase())),
        "DOMAIN-WILDCARD" => Some(wildcard_match(&payload.to_ascii_lowercase(), host)),
        "IP-CIDR" => match ip {
            Some(ip) => ip_in_cidr(ip, payload, false),
            None => Some(false),
        },
        "IP-CIDR6" => match ip {
            Some(ip) => ip_in_cidr(ip, payload, true),
            None => Some(false),
        },
        _ => None,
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
    let (host, ip) = normalize_input(input);
    let kind = if ip.is_some() { "ip" } else { "domain" }.to_string();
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

        if !SUPPORTED_RULE_TYPES.contains(&raw_type.as_str()) {
            // Leak-protection guard rules are port/network predicates that a
            // host/IP-only test input can never satisfy, so they cannot shadow
            // the evaluated rule. Report the result as exact instead of diluting
            // every test with "approximate" whenever TUN protection is on.
            if rule.source != RuleSource::Guard {
                unsupported_before += 1;
                unsupported_total += 1;
            }
            continue;
        }

        match rule_matches(&raw_type, &payload, &host, ip) {
            Some(true) => {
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
            Some(false) => {}
            None => {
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
            source: RuleSource::Subscription,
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
        let result = evaluate(&planned, "www.example.com");
        let matched = result.matched.expect("should match custom rule");
        assert_eq!(matched.position, 4);
        assert_eq!(matched.source, RuleSource::Custom);
        assert!(!result.approximate);
        assert_eq!(result.skipped_unsupported, 0);

        // A supported guard rule still participates and can win.
        let blocked = evaluate(&planned, "dns.google");
        let matched = blocked.matched.expect("guard rule should match");
        assert_eq!(matched.position, 3);
        assert_eq!(matched.source, RuleSource::Guard);
    }
}
