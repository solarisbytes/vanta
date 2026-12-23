use crate::core::models::AppSettings;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

/// Profile info nodes (`剩余流量：100G`, `套餐到期：…`, `官网地址`) carry
/// account text instead of a usable server; exclude them from `filter` egress policies
/// and `include-all` groups while avoiding false positives on real nodes such as
/// `中国香港-HK-1-流量倍率:0.7`. Kept identical to `src/lib/infoNodes.ts`.
pub const INFO_NODE_EXCLUDE_FILTER: &str = r"(?i)(剩余|到期|过期|官网|套餐|重置|已用流量|可用流量|总流量|流量统计|流量不足|流量用尽|发放新流量|流量\s*(?:[:：]|\d)|expire|website|official|traffic\s*(?:left|remain|reset|used|limit|stat|[:：]|\d)|(?:left|remain(?:ing)?|used|total)\s*traffic)";

fn info_node_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(INFO_NODE_EXCLUDE_FILTER).expect("valid info node regex"))
}

pub fn is_info_node(name: &str) -> bool {
    info_node_regex().is_match(name)
}

/// Global subscription node filter: built-in info-node detection plus
/// case-insensitive substring keywords from settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InfoNodeFilter {
    pub enabled: bool,
    pub blocklist: Vec<String>,
}

impl InfoNodeFilter {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self::new(settings.filter_info_nodes, &settings.info_node_blocklist)
    }

    pub fn new(enabled: bool, blocklist: &[String]) -> Self {
        let mut seen = HashSet::new();
        let mut normalized = Vec::new();
        for raw in blocklist {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                continue;
            }
            let lowered = trimmed.to_lowercase();
            if seen.insert(lowered.clone()) {
                normalized.push(lowered);
            }
        }
        Self {
            enabled,
            blocklist: normalized,
        }
    }

    pub fn matches(&self, name: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if is_info_node(name) {
            return true;
        }
        if self.blocklist.is_empty() {
            return false;
        }
        let lower = name.to_lowercase();
        self.blocklist.iter().any(|keyword| lower.contains(keyword))
    }

    /// Regex for Mihomo proxy-provider `exclude-filter`.
    pub fn exclude_filter_regex(&self) -> String {
        build_exclude_filter_regex(&self.blocklist, None)
    }
}

/// Trim tokens, drop empty strings, and deduplicate while preserving first-seen order.
pub fn normalize_tokens(tokens: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tokens.len());
    for token in tokens {
        let trimmed = token.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

pub fn trim_non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn token_alternation_regex(tokens: &[String]) -> Option<String> {
    if tokens.is_empty() {
        return None;
    }
    let escaped: Vec<String> = tokens.iter().map(|t| regex::escape(t)).collect();
    Some(format!("(?i)(?:{})", escaped.join("|")))
}

/// Build the Mihomo `filter` regex used for `use` proxy-providers.
/// Returns `None` when both `include` and `custom_filter` are empty.
pub fn build_filter_regex(include: &[String], custom_filter: Option<&str>) -> Option<String> {
    let token_part = token_alternation_regex(include);
    let custom_part = trim_non_empty(custom_filter);
    match (token_part, custom_part) {
        (Some(tok), Some(custom)) => Some(format!("(?:{tok})|(?:{custom})")),
        (Some(tok), None) => Some(tok),
        (None, Some(custom)) => Some(custom.to_string()),
        (None, None) => None,
    }
}

/// Build the Mihomo `exclude-filter` regex used for `use` proxy-providers.
/// Always includes `INFO_NODE_EXCLUDE_FILTER` and wraps every branch in `(?:...)`.
pub fn build_exclude_filter_regex(exclude: &[String], custom_exclude: Option<&str>) -> String {
    build_exclude_filter_regex_with_info(exclude, custom_exclude, true)
}

fn build_exclude_filter_regex_with_info(
    exclude: &[String],
    custom_exclude: Option<&str>,
    include_info_nodes: bool,
) -> String {
    let mut parts = Vec::new();
    if include_info_nodes {
        parts.push(format!("(?:{INFO_NODE_EXCLUDE_FILTER})"));
    }
    if let Some(tok) = token_alternation_regex(exclude) {
        parts.push(format!("(?:{tok})"));
    }
    if let Some(custom) = trim_non_empty(custom_exclude) {
        parts.push(format!("(?:{custom})"));
    }
    parts.join("|")
}

/// Case-insensitive substring match against any normalized token (OR semantics).
pub fn matches_any_token(name: &str, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return false;
    }
    let lower = name.to_lowercase();
    tokens.iter().any(|tok| lower.contains(&tok.to_lowercase()))
}

#[derive(Debug, Clone)]
pub struct FilterRegexError {
    pub field: &'static str,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct EvaluatedFilterEgress {
    pub matched_static_nodes: Vec<String>,
    pub provider_filter: Option<String>,
    pub provider_exclude_filter: String,
}

/// Validate custom & combined regexes and evaluate static nodes against a `filter` egress.
pub fn evaluate_filter_egress(
    static_nodes: &[String],
    include: &[String],
    exclude: &[String],
    custom_filter: Option<&str>,
    custom_exclude: Option<&str>,
    exclude_info_nodes: bool,
) -> Result<EvaluatedFilterEgress, FilterRegexError> {
    let include_norm = normalize_tokens(include);
    let exclude_norm = normalize_tokens(exclude);
    let custom_filter_trimmed = trim_non_empty(custom_filter);
    let custom_exclude_trimmed = trim_non_empty(custom_exclude);

    let custom_filter_re = match custom_filter_trimmed {
        Some(pat) => Some(Regex::new(pat).map_err(|err| FilterRegexError {
            field: "egress.customFilter",
            reason: err.to_string(),
        })?),
        None => None,
    };

    let custom_exclude_re = match custom_exclude_trimmed {
        Some(pat) => Some(Regex::new(pat).map_err(|err| FilterRegexError {
            field: "egress.customExclude",
            reason: err.to_string(),
        })?),
        None => None,
    };

    let provider_filter = build_filter_regex(&include_norm, custom_filter_trimmed);
    if let Some(ref combined) = provider_filter {
        Regex::new(combined).map_err(|err| FilterRegexError {
            field: "egress.customFilter",
            reason: err.to_string(),
        })?;
    }

    let provider_exclude_filter = build_exclude_filter_regex_with_info(
        &exclude_norm,
        custom_exclude_trimmed,
        exclude_info_nodes,
    );
    if !provider_exclude_filter.is_empty() {
        Regex::new(&provider_exclude_filter).map_err(|err| FilterRegexError {
            field: "egress.customExclude",
            reason: err.to_string(),
        })?;
    }

    let has_include_criteria = !include_norm.is_empty() || custom_filter_re.is_some();
    let mut seen = HashSet::new();
    let mut matched_static_nodes = Vec::new();

    for node in static_nodes {
        let name = node.trim();
        if name.is_empty() || (exclude_info_nodes && is_info_node(name)) {
            continue;
        }
        let included = if !has_include_criteria {
            true
        } else {
            matches_any_token(name, &include_norm)
                || custom_filter_re
                    .as_ref()
                    .is_some_and(|re| re.is_match(name))
        };
        if !included {
            continue;
        }
        let excluded = matches_any_token(name, &exclude_norm)
            || custom_exclude_re
                .as_ref()
                .is_some_and(|re| re.is_match(name));
        if excluded {
            continue;
        }
        if seen.insert(name.to_string()) {
            matched_static_nodes.push(name.to_string());
        }
    }

    Ok(EvaluatedFilterEgress {
        matched_static_nodes,
        provider_filter,
        provider_exclude_filter,
    })
}
