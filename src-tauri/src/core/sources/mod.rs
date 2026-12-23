pub mod compile;
pub mod diagnostics;
pub mod fetch;
pub mod manifest;
pub mod parse;
pub mod store;
pub mod update;

#[cfg(test)]
mod tests;

use crate::core::models::{LocalizedDiagnostic, TargetRef};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const SOURCES_VERSION: u32 = 1;
pub const MAX_SOURCES: usize = 16;
pub const MAX_SETS_PER_SOURCE: usize = 64;
pub const MAX_SLOTS_PER_MANIFEST: usize = 32;
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_SET_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_SET_ENTRIES: usize = 200_000;
pub const MAX_LINE_BYTES: usize = 4096;
pub const MAX_SOURCE_SNAPSHOT_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_TOTAL_SNAPSHOT_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_INTERVAL_HOURS: u32 = 8760;
pub const MAX_REDIRECTS: usize = 3;
pub const CONNECT_TIMEOUT_SECS: u64 = 10;
pub const TOTAL_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum RuleBehavior {
    Domain,
    Ipcidr,
    Classical,
}

impl RuleBehavior {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Domain => "domain",
            Self::Ipcidr => "ipcidr",
            Self::Classical => "classical",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum RuleFormat {
    Yaml,
    Text,
    Mrs,
}

impl RuleFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Text => "text",
            Self::Mrs => "mrs",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Text => "txt",
            Self::Mrs => "mrs",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SourceStatus {
    #[default]
    Idle,
    Ok,
    Stale,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceError {
    pub code: String,
    pub message: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ManifestMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotMeta {
    pub sha256: String,
    pub path: String,
    pub bytes: u64,
    pub fetched_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSlot {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSet {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub behavior: RuleBehavior,
    pub format: RuleFormat,
    pub url: String,
    pub intent: String,
    #[serde(default)]
    pub interval_hours: Option<u32>,
    #[serde(default)]
    pub pinned_sha256: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub snapshot: Option<SnapshotMeta>,
    #[serde(default)]
    pub previous: Option<SnapshotMeta>,
    #[serde(default)]
    pub entry_count: Option<u32>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSource {
    pub id: String,
    pub name: String,
    pub manifest_url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub priority: u32,
    #[serde(default)]
    pub bindings: BTreeMap<String, TargetRef>,
    #[serde(default)]
    pub slots: Vec<RemoteSlot>,
    #[serde(default)]
    pub set_enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub last_manifest: Option<ManifestMeta>,
    #[serde(default)]
    pub sets: Vec<RemoteSet>,
    #[serde(default)]
    pub status: SourceStatus,
    #[serde(default)]
    pub last_error: Option<SourceError>,
    #[serde(default)]
    pub last_checked_at: Option<i64>,
    #[serde(default)]
    pub last_success_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourcesFile {
    pub version: u32,
    #[serde(default)]
    pub sources: Vec<RemoteSource>,
}

impl Default for SourcesFile {
    fn default() -> Self {
        Self {
            version: SOURCES_VERSION,
            sources: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSourceView {
    pub id: String,
    pub name: String,
    pub manifest_url: String,
    pub enabled: bool,
    pub priority: u32,
    pub bindings: BTreeMap<String, TargetRef>,
    pub slots: Vec<RemoteSlot>,
    pub status: SourceStatus,
    pub last_error: Option<SourceError>,
    pub last_checked_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub sets: Vec<RemoteSetView>,
    pub diagnostics: Vec<LocalizedDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSetView {
    pub id: String,
    pub name: Option<String>,
    pub behavior: RuleBehavior,
    pub format: RuleFormat,
    pub intent: String,
    pub enabled: bool,
    pub interval_hours: Option<u32>,
    pub entry_count: Option<u32>,
    pub snapshot_sha256: Option<String>,
    pub previous_sha256: Option<String>,
    pub snapshot_bytes: Option<u64>,
    pub fetched_at: Option<i64>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemotePackPreview {
    pub name: String,
    pub version: Option<String>,
    pub updated_at: Option<String>,
    pub slots: Vec<RemoteSlot>,
    pub sets: Vec<RemoteSetPreview>,
    pub diagnostics: Vec<LocalizedDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSetPreview {
    pub id: String,
    pub name: Option<String>,
    pub behavior: RuleBehavior,
    pub format: RuleFormat,
    pub intent: String,
    pub interval_hours: Option<u32>,
    pub pinned_sha256: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourcesBackup {
    #[serde(default)]
    pub sources: Vec<RemoteSourceBackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_sources: Option<Box<SourcesFile>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSourceBackup {
    pub id: String,
    pub name: String,
    pub manifest_url: String,
    pub enabled: bool,
    pub priority: u32,
    #[serde(default)]
    pub bindings: BTreeMap<String, TargetRef>,
    #[serde(default)]
    pub set_enabled: BTreeMap<String, bool>,
}

pub fn is_valid_identifier(raw: &str) -> bool {
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    raw.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

pub fn is_valid_source_id(raw: &str) -> bool {
    raw.strip_prefix("src-").is_some_and(|rest| {
        rest.len() == 12
            && rest
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

pub fn new_source_id() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
    let bytes = uuid::Uuid::new_v4();
    let mut out = String::from("src-");
    for byte in bytes.as_bytes().iter().take(12) {
        out.push(ALPHABET[(byte % 32) as usize] as char);
    }
    out
}

pub fn provider_name(source_id: &str, set_id: &str) -> String {
    format!("vanta-remote-{source_id}__{set_id}")
}

pub fn snapshot_rel_path(
    source_id: &str,
    set_id: &str,
    sha256: &str,
    format: RuleFormat,
) -> String {
    format!("sources/{source_id}/{set_id}/{sha256}.{}", format.ext())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

pub fn redact_url(raw: &str) -> String {
    crate::core::import::redact_remote_url_summary(raw)
}

pub fn source_to_view(source: &RemoteSource) -> RemoteSourceView {
    RemoteSourceView {
        id: source.id.clone(),
        name: source.name.clone(),
        manifest_url: redact_url(&source.manifest_url),
        enabled: source.enabled,
        priority: source.priority,
        bindings: source.bindings.clone(),
        slots: source.slots.clone(),
        status: source.status,
        last_error: source.last_error.as_ref().map(|err| SourceError {
            code: err.code.clone(),
            message: err.message.clone(),
            at: err.at,
        }),
        last_checked_at: source.last_checked_at,
        last_success_at: source.last_success_at,
        sets: source
            .sets
            .iter()
            .map(|set| RemoteSetView {
                id: set.id.clone(),
                name: set.name.clone(),
                behavior: set.behavior,
                format: set.format,
                intent: set.intent.clone(),
                enabled: set.enabled,
                interval_hours: set.interval_hours,
                entry_count: set.entry_count,
                snapshot_sha256: set.snapshot.as_ref().map(|s| s.sha256.clone()),
                previous_sha256: set.previous.as_ref().map(|s| s.sha256.clone()),
                snapshot_bytes: set.snapshot.as_ref().map(|s| s.bytes),
                fetched_at: set.snapshot.as_ref().map(|s| s.fetched_at),
                url: redact_url(&set.url),
            })
            .collect(),
        diagnostics: Vec::new(),
    }
}

pub fn export_backup(file: &SourcesFile) -> SourcesBackup {
    SourcesBackup {
        full_sources: None,
        sources: file
            .sources
            .iter()
            .map(|source| RemoteSourceBackup {
                id: source.id.clone(),
                name: source.name.clone(),
                manifest_url: source.manifest_url.clone(),
                enabled: source.enabled,
                priority: source.priority,
                bindings: source.bindings.clone(),
                set_enabled: source.set_enabled.clone(),
            })
            .collect(),
    }
}

pub fn import_backup(backup: &SourcesBackup) -> SourcesFile {
    if let Some(full) = backup.full_sources.as_deref() {
        if full.version == SOURCES_VERSION {
            let mut file = full.clone();
            let mut seen = std::collections::HashSet::new();
            file.sources.retain(|source| {
                is_valid_source_id(&source.id)
                    && crate::core::profile_store::validate_remote_url(&source.manifest_url).is_ok()
                    && seen.insert(source.id.clone())
            });
            file.sources.truncate(MAX_SOURCES);
            return file;
        }
    }
    let mut sources = Vec::new();
    for source in &backup.sources {
        if sources.len() >= MAX_SOURCES {
            break;
        }
        if !is_valid_source_id(&source.id)
            || crate::core::profile_store::validate_remote_url(&source.manifest_url).is_err()
        {
            continue;
        }
        sources.push(RemoteSource {
            id: source.id.clone(),
            name: source.name.clone(),
            manifest_url: source.manifest_url.clone(),
            enabled: source.enabled,
            priority: source.priority,
            bindings: source.bindings.clone(),
            slots: Vec::new(),
            set_enabled: source.set_enabled.clone(),
            last_manifest: None,
            sets: Vec::new(),
            status: SourceStatus::Stale,
            last_error: None,
            last_checked_at: None,
            last_success_at: None,
        });
    }
    SourcesFile {
        version: SOURCES_VERSION,
        sources,
    }
}

pub fn interval_due(last_ms: Option<i64>, interval_hours: u32, now_ms: i64) -> bool {
    if interval_hours == 0 {
        return false;
    }
    let last = last_ms.unwrap_or(0);
    if last <= 0 {
        return true;
    }
    now_ms.saturating_sub(last) >= i64::from(interval_hours) * 60 * 60 * 1000
}
