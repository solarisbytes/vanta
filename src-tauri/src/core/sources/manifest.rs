use super::diagnostics::{SourceIssue, REMOTE_LIMIT_EXCEEDED, REMOTE_SCHEMA_UNSUPPORTED};
use super::{
    is_valid_identifier, is_valid_sha256_hex, RuleBehavior, RuleFormat, MAX_INTERVAL_HOURS,
    MAX_MANIFEST_BYTES, MAX_SETS_PER_SOURCE, MAX_SLOTS_PER_MANIFEST,
};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawManifest {
    schema: u32,
    name: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    slots: Vec<RawSlot>,
    sets: Vec<RawSet>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawSlot {
    id: String,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawSet {
    id: String,
    #[serde(default)]
    name: Option<String>,
    behavior: RuleBehavior,
    format: RuleFormat,
    url: String,
    intent: String,
    #[serde(default)]
    interval_hours: Option<u32>,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestSlot {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestSet {
    pub id: String,
    pub name: Option<String>,
    pub behavior: RuleBehavior,
    pub format: RuleFormat,
    pub url: String,
    pub intent: String,
    pub interval_hours: Option<u32>,
    pub pinned_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedManifest {
    pub name: String,
    pub version: Option<String>,
    pub updated_at: Option<String>,
    pub slots: Vec<ManifestSlot>,
    pub sets: Vec<ManifestSet>,
}

fn issue(code: &'static str, detail: impl Into<String>) -> SourceIssue {
    SourceIssue::detail(code, detail)
}

pub fn parse_manifest(bytes: &[u8]) -> Result<ParsedManifest, SourceIssue> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(issue(
            REMOTE_LIMIT_EXCEEDED,
            format!("manifest exceeds {MAX_MANIFEST_BYTES} bytes"),
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| {
        issue(
            REMOTE_SCHEMA_UNSUPPORTED,
            format!("manifest is not UTF-8: {e}"),
        )
    })?;
    let raw: RawManifest = serde_yaml_ng::from_str(text).map_err(|e| {
        issue(
            REMOTE_SCHEMA_UNSUPPORTED,
            format!("manifest parse failed: {e}"),
        )
    })?;
    if raw.schema != 1 {
        return Err(issue(
            REMOTE_SCHEMA_UNSUPPORTED,
            format!("unsupported manifest schema: {}", raw.schema),
        ));
    }
    let name = raw.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 128 {
        return Err(issue(
            REMOTE_SCHEMA_UNSUPPORTED,
            "manifest name must be 1..=128 characters",
        ));
    }
    if raw.slots.len() > MAX_SLOTS_PER_MANIFEST {
        return Err(issue(
            REMOTE_LIMIT_EXCEEDED,
            format!("too many slots: {}", raw.slots.len()),
        ));
    }
    if raw.sets.len() > MAX_SETS_PER_SOURCE {
        return Err(issue(
            REMOTE_LIMIT_EXCEEDED,
            format!("too many sets: {}", raw.sets.len()),
        ));
    }
    let mut slots = Vec::with_capacity(raw.slots.len());
    let mut slot_ids = std::collections::HashSet::new();
    for slot in raw.slots {
        if !is_valid_identifier(&slot.id) {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("invalid slot id: {}", slot.id),
            ));
        }
        if !slot_ids.insert(slot.id.clone()) {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("duplicate slot id: {}", slot.id),
            ));
        }
        let slot_name = slot
            .name
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if slot_name
            .as_ref()
            .is_some_and(|value| value.chars().count() > 128)
        {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("slot name too long: {}", slot.id),
            ));
        }
        slots.push(ManifestSlot {
            id: slot.id,
            name: slot_name,
        });
    }

    let mut sets = Vec::with_capacity(raw.sets.len());
    let mut set_ids = std::collections::HashSet::new();
    for set in raw.sets {
        if !is_valid_identifier(&set.id) {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("invalid set id: {}", set.id),
            ));
        }
        if !set_ids.insert(set.id.clone()) {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("duplicate set id: {}", set.id),
            ));
        }
        if !slot_ids.contains(&set.intent) {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("set {} references unknown intent {}", set.id, set.intent),
            ));
        }
        if set.format == RuleFormat::Mrs && set.behavior == RuleBehavior::Classical {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("set {} uses unsupported classical mrs format", set.id),
            ));
        }
        if let Some(interval) = set.interval_hours {
            if interval == 0 || interval > MAX_INTERVAL_HOURS {
                return Err(issue(
                    REMOTE_LIMIT_EXCEEDED,
                    format!("set {} intervalHours out of range", set.id),
                ));
            }
        }
        if let Some(ref sha) = set.sha256 {
            if !is_valid_sha256_hex(sha) {
                return Err(issue(
                    REMOTE_SCHEMA_UNSUPPORTED,
                    format!("set {} sha256 must be 64 lowercase hex characters", set.id),
                ));
            }
        }
        let url = set.url.trim().to_string();
        crate::core::profile_store::validate_remote_url(&url).map_err(|e| {
            issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("set {} url: {e}", set.id),
            )
        })?;
        let set_name = set
            .name
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if set_name
            .as_ref()
            .is_some_and(|value| value.chars().count() > 128)
        {
            return Err(issue(
                REMOTE_SCHEMA_UNSUPPORTED,
                format!("set name too long: {}", set.id),
            ));
        }
        sets.push(ManifestSet {
            id: set.id,
            name: set_name,
            behavior: set.behavior,
            format: set.format,
            url,
            intent: set.intent,
            interval_hours: set.interval_hours,
            pinned_sha256: set.sha256,
        });
    }

    Ok(ParsedManifest {
        name,
        version: raw.version,
        updated_at: raw.updated_at,
        slots,
        sets,
    })
}
