use super::diagnostics::{
    SourceIssue, REMOTE_BEHAVIOR_MISMATCH, REMOTE_LIMIT_EXCEEDED, REMOTE_UNSUPPORTED_RULE_TYPE,
};
use super::{RuleBehavior, RuleFormat, MAX_LINE_BYTES, MAX_SET_BYTES, MAX_SET_ENTRIES};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSet {
    pub entry_count: Option<u32>,
}

fn issue(code: &'static str, detail: impl Into<String>) -> SourceIssue {
    SourceIssue::detail(code, detail)
}

const ALLOWED_CLASSICAL_TYPES: &[&str] = &[
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-WILDCARD",
    "IP-CIDR",
    "IP-CIDR6",
    "SRC-IP-CIDR",
    "DST-PORT",
    "SRC-PORT",
    "NETWORK",
    "PROCESS-NAME",
    "PROCESS-PATH",
];

fn validate_domain_entry(raw: &str) -> Result<String, SourceIssue> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("+.")
        .or_else(|| trimmed.strip_prefix("*."))
        .unwrap_or(trimmed);
    if rest.is_empty()
        || rest.len() > 253
        || rest.contains(',')
        || rest.contains('/')
        || rest.contains(':')
        || rest.contains('*')
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
        || rest.contains("..")
    {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("invalid domain entry: {trimmed}"),
        ));
    }
    if rest.parse::<IpAddr>().is_ok() {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("domain set must not contain IP literal: {trimmed}"),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_cidr(raw: &str) -> Result<(), SourceIssue> {
    let trimmed = raw.trim();
    let Some((addr, prefix)) = trimmed.split_once('/') else {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("invalid CIDR entry: {trimmed}"),
        ));
    };
    let ip: IpAddr = addr.trim().parse().map_err(|_| {
        issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("invalid CIDR address: {trimmed}"),
        )
    })?;
    let prefix: u8 = prefix.trim().parse().map_err(|_| {
        issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("invalid CIDR prefix: {trimmed}"),
        )
    })?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    if prefix > max {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("CIDR prefix out of range: {trimmed}"),
        ));
    }
    Ok(())
}

fn validate_port(raw: &str) -> Result<(), SourceIssue> {
    let trimmed = raw.trim();
    let check = |part: &str| -> bool { part.parse::<u16>().is_ok_and(|port| port > 0) };
    if let Some((start, end)) = trimmed.split_once('-') {
        if check(start) && check(end) && start.parse::<u16>().ok() <= end.parse::<u16>().ok() {
            return Ok(());
        }
    } else if check(trimmed) {
        return Ok(());
    }
    Err(issue(
        REMOTE_BEHAVIOR_MISMATCH,
        format!("invalid port entry: {trimmed}"),
    ))
}

fn validate_classical_line(raw: &str) -> Result<String, SourceIssue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_LINE_BYTES {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            "classical rule line is empty or too long",
        ));
    }
    let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
    if parts.len() < 2 {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("classical rule missing payload: {trimmed}"),
        ));
    }
    let rule_type = parts[0].to_ascii_uppercase();
    if !ALLOWED_CLASSICAL_TYPES.contains(&rule_type.as_str()) {
        return Err(SourceIssue::new(
            REMOTE_UNSUPPORTED_RULE_TYPE,
            &[("ruleType", rule_type)],
        ));
    }
    let payload = parts[1];
    if payload.is_empty() {
        return Err(issue(
            REMOTE_BEHAVIOR_MISMATCH,
            format!("classical rule missing payload: {trimmed}"),
        ));
    }
    match rule_type.as_str() {
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" => {
            validate_domain_entry(payload)?;
        }
        "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR" => validate_cidr(payload)?,
        "DST-PORT" | "SRC-PORT" => validate_port(payload)?,
        "NETWORK" => {
            let lower = payload.to_ascii_lowercase();
            if lower != "tcp" && lower != "udp" {
                return Err(issue(
                    REMOTE_BEHAVIOR_MISMATCH,
                    format!("invalid NETWORK payload: {payload}"),
                ));
            }
        }
        _ => {}
    }
    for modifier in parts.iter().skip(2) {
        if !modifier.eq_ignore_ascii_case("no-resolve") {
            return Err(issue(
                REMOTE_BEHAVIOR_MISMATCH,
                format!("unsupported rule modifier in: {trimmed}"),
            ));
        }
    }
    Ok(trimmed.to_string())
}

fn extract_entries(format: RuleFormat, bytes: &[u8]) -> Result<Option<Vec<String>>, SourceIssue> {
    match format {
        RuleFormat::Mrs => {
            if bytes.is_empty() {
                return Err(issue(REMOTE_BEHAVIOR_MISMATCH, "empty mrs file"));
            }
            let prefix =
                String::from_utf8_lossy(&bytes[..bytes.len().min(64)]).to_ascii_lowercase();
            if prefix.contains("<!doctype") || prefix.contains("<html") {
                return Err(issue(
                    REMOTE_BEHAVIOR_MISMATCH,
                    "mrs file looks like an HTML error page",
                ));
            }
            Ok(None)
        }
        RuleFormat::Text => {
            let text = std::str::from_utf8(bytes).map_err(|e| {
                issue(
                    REMOTE_BEHAVIOR_MISMATCH,
                    format!("text set is not UTF-8: {e}"),
                )
            })?;
            let mut entries = Vec::new();
            for (idx, line) in text.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if trimmed.len() > MAX_LINE_BYTES {
                    return Err(issue(
                        REMOTE_LIMIT_EXCEEDED,
                        format!("line {} exceeds {MAX_LINE_BYTES} bytes", idx + 1),
                    ));
                }
                entries.push(trimmed.to_string());
                if entries.len() > MAX_SET_ENTRIES {
                    return Err(issue(
                        REMOTE_LIMIT_EXCEEDED,
                        format!("set exceeds {MAX_SET_ENTRIES} entries"),
                    ));
                }
            }
            Ok(Some(entries))
        }
        RuleFormat::Yaml => {
            let text = std::str::from_utf8(bytes).map_err(|e| {
                issue(
                    REMOTE_BEHAVIOR_MISMATCH,
                    format!("yaml set is not UTF-8: {e}"),
                )
            })?;
            let value: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).map_err(|e| {
                issue(
                    REMOTE_BEHAVIOR_MISMATCH,
                    format!("yaml set parse failed: {e}"),
                )
            })?;
            let sequence = value
                .as_mapping()
                .and_then(|map| map.get(serde_yaml_ng::Value::from("payload")))
                .and_then(serde_yaml_ng::Value::as_sequence)
                .or_else(|| value.as_sequence())
                .ok_or_else(|| {
                    issue(
                        REMOTE_BEHAVIOR_MISMATCH,
                        "yaml set must contain a payload sequence",
                    )
                })?;
            let mut entries = Vec::with_capacity(sequence.len());
            for item in sequence {
                let Some(line) = item.as_str() else {
                    return Err(issue(
                        REMOTE_BEHAVIOR_MISMATCH,
                        "yaml payload entries must be strings",
                    ));
                };
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if trimmed.len() > MAX_LINE_BYTES {
                    return Err(issue(
                        REMOTE_LIMIT_EXCEEDED,
                        format!("yaml entry exceeds {MAX_LINE_BYTES} bytes"),
                    ));
                }
                entries.push(trimmed.to_string());
                if entries.len() > MAX_SET_ENTRIES {
                    return Err(issue(
                        REMOTE_LIMIT_EXCEEDED,
                        format!("set exceeds {MAX_SET_ENTRIES} entries"),
                    ));
                }
            }
            Ok(Some(entries))
        }
    }
}

pub fn validate_set_content(
    format: RuleFormat,
    behavior: RuleBehavior,
    bytes: &[u8],
) -> Result<ParsedSet, SourceIssue> {
    if bytes.len() > MAX_SET_BYTES {
        return Err(issue(
            REMOTE_LIMIT_EXCEEDED,
            format!("set exceeds {MAX_SET_BYTES} bytes"),
        ));
    }
    let entries = extract_entries(format, bytes)?;
    let Some(entries) = entries else {
        return Ok(ParsedSet { entry_count: None });
    };
    let count = entries.len();
    match behavior {
        RuleBehavior::Domain => {
            for entry in &entries {
                validate_domain_entry(entry)?;
            }
        }
        RuleBehavior::Ipcidr => {
            for entry in &entries {
                validate_cidr(entry)?;
            }
        }
        RuleBehavior::Classical => {
            for entry in &entries {
                validate_classical_line(entry)?;
            }
        }
    }
    Ok(ParsedSet {
        entry_count: Some(count as u32),
    })
}

/// Expand a validated snapshot into concrete rule payload entries for rule testing.
/// Returns `None` for `mrs` snapshots (not expandable locally).
pub fn expand_set_entries(
    format: RuleFormat,
    behavior: RuleBehavior,
    bytes: &[u8],
) -> Result<Option<Vec<String>>, String> {
    let entries = extract_entries(format, bytes).map_err(|issue| issue.message())?;
    let Some(entries) = entries else {
        return Ok(None);
    };
    for entry in &entries {
        let result = match behavior {
            RuleBehavior::Domain => validate_domain_entry(entry).map(|_| ()),
            RuleBehavior::Ipcidr => validate_cidr(entry),
            RuleBehavior::Classical => validate_classical_line(entry).map(|_| ()),
        };
        result.map_err(|issue| issue.message())?;
    }
    Ok(Some(entries))
}
