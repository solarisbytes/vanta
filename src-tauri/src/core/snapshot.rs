use crate::core::config_engine::count_yaml_entities;
use crate::core::models::{
    LegacyOverrideConfigV1, OverrideFileV2, ProfileComposition, ProfileMeta, RestorePreview,
    RestoreProfilePreview, OVERRIDES_VERSION_V2,
};
use crate::core::paths::AppPaths;
use crate::core::profile_store;
use crate::core::storage::{atomic_write_text, JsonFile, LoadOutcome};
use crate::core::version::app_version;
use crate::t;
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use uuid::Uuid;

pub const SNAPSHOT_FORMAT: &str = "vanta-mihomo-backup";
/// Pre-rename format tag still accepted when restoring older backups.
pub const LEGACY_SNAPSHOT_FORMAT: &str = "clash-mihomo-backup";
const SNAPSHOT_FILE_PREFIX: &str = "vanta-backup_";
/// Pre-rename file name prefix still accepted when listing older backups.
const LEGACY_SNAPSHOT_FILE_PREFIX: &str = "clash-backup_";
pub const SNAPSHOT_VERSION: u32 = 4;
pub const MIN_SUPPORTED_SNAPSHOT_VERSION: u32 = 2;

/// Overrides embedded inside a backup snapshot: v3 writes `V2`, while legacy v2
/// snapshots still deserialize as `V1` and are migrated against the snapshot's own
/// composed topology during preview and restore.
#[derive(Debug, Clone, PartialEq)]
pub enum SnapshotOverrides {
    V2(OverrideFileV2),
    V1(LegacyOverrideConfigV1),
}

impl Serialize for SnapshotOverrides {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::V2(v2) => v2.serialize(serializer),
            Self::V1(v1) => v1.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SnapshotOverrides {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let obj = value
            .as_object()
            .ok_or_else(|| serde::de::Error::custom("globalOverrides must be a JSON object"))?;
        match obj.get("version") {
            None => serde_json::from_value::<LegacyOverrideConfigV1>(value)
                .map(SnapshotOverrides::V1)
                .map_err(serde::de::Error::custom),
            Some(ver) => {
                let v = ver.as_u64().ok_or_else(|| {
                    serde::de::Error::custom("overrides version must be an integer")
                })?;
                if v == 1 {
                    serde_json::from_value::<LegacyOverrideConfigV1>(value)
                        .map(SnapshotOverrides::V1)
                        .map_err(serde::de::Error::custom)
                } else if v == u64::from(OVERRIDES_VERSION_V2) {
                    serde_json::from_value::<OverrideFileV2>(value)
                        .map(SnapshotOverrides::V2)
                        .map_err(serde::de::Error::custom)
                } else {
                    Err(serde::de::Error::custom(format!(
                        "unsupported overrides version: {v}"
                    )))
                }
            }
        }
    }
}
pub const MAX_SNAPSHOT_FILE_BYTES: usize = 72 * 1024 * 1024;
pub const MAX_PLAINTEXT_BYTES: usize = 64 * 1024 * 1024;
const MAX_PROFILES: usize = 200;
const MAX_PROFILE_YAML_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOTAL_YAML_BYTES: usize = 48 * 1024 * 1024;
const LOCAL_SAFETY_BACKUP_KEEP: usize = 5;
const PRE_UPGRADE_KEEP: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotProfile {
    pub id: String,
    pub name: String,
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(rename = "type")]
    pub profile_type: String,
    #[serde(default)]
    pub updated_at: i64,
    pub yaml: String,
}

/// Domain-level, portable state. Deliberately excludes device preferences, controller secrets,
/// UI state, derived profile statistics and runtime/cache files.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPayload {
    pub format: String,
    pub version: u32,
    pub created_at: i64,
    pub app_version: String,
    pub device_id: String,
    pub profiles: Vec<SnapshotProfile>,
    #[serde(default)]
    pub global_overrides: Option<SnapshotOverrides>,
    #[serde(default)]
    pub composition: Option<ProfileComposition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_sources: Option<crate::core::sources::SourcesBackup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_snapshot_files: Vec<RemoteSnapshotFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSnapshotFile {
    pub path: String,
    pub sha256: String,
    pub bytes_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotFileInfo {
    pub file_name: String,
    pub device_id: String,
    pub created_at: i64,
    pub revision: String,
    pub encrypted: bool,
}

#[derive(Debug, Clone)]
pub struct ApplyOutcome {
    pub applied: Vec<String>,
    pub skipped: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestoreJournal {
    safety_backup_file: String,
    started_at: i64,
}

/// Export the current local domain state. Caller must hold the state write gate.
pub fn export_snapshot(
    paths: &AppPaths,
    device_id: &str,
    app_version: &str,
) -> Result<SnapshotPayload, String> {
    let profiles = match JsonFile::secret(&paths.profiles_index).load::<Vec<ProfileMeta>>() {
        LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => value,
        LoadOutcome::Missing => Vec::new(),
        LoadOutcome::Corrupt { err, .. } => {
            return Err(t!("core.snapshot.localProfileIndexCorrupt", err = err));
        }
    };
    if profiles.len() > MAX_PROFILES {
        return Err(t!(
            "core.snapshot.tooManyProfilesForBackup",
            MAX_PROFILES = MAX_PROFILES
        ));
    }
    let mut items = Vec::with_capacity(profiles.len());
    for profile in profiles {
        if !is_valid_profile_id(&profile.id) {
            return Err(t!(
                "core.snapshot.invalidProfileIdForBackup",
                arg0 = profile.id
            ));
        }
        let yaml = profile_store::read_profile_yaml(paths, &profile.id)
            .map_err(|e| t!("core.manager.readProfileFailed", arg0 = profile.name, e = e))?;
        items.push(SnapshotProfile {
            id: profile.id,
            name: profile.name,
            url: profile.url,
            headers: profile.headers,
            profile_type: profile.profile_type,
            updated_at: profile.updated_at,
            yaml,
        });
    }
    let global_overrides = match profile_store::load_global_overrides_disk_outcome(paths) {
        profile_store::OverridesDiskOutcome::V2(value)
        | profile_store::OverridesDiskOutcome::RecoveredV2 { value, .. } => {
            Some(SnapshotOverrides::V2(value))
        }
        // Preserve a still-unmigrated legacy v1 file in the snapshot so restore can
        // migrate it against the snapshot's own topology instead of dropping overrides.
        profile_store::OverridesDiskOutcome::LegacyV1 { config, .. } => {
            Some(SnapshotOverrides::V1(config))
        }
        profile_store::OverridesDiskOutcome::Missing
        | profile_store::OverridesDiskOutcome::UnsupportedVersion(_)
        | profile_store::OverridesDiskOutcome::Corrupt { .. } => None,
    };
    let composition = match profile_store::load_settings_outcome(paths) {
        LoadOutcome::Ok(settings)
        | LoadOutcome::Recovered {
            value: settings, ..
        } => {
            let sanitized = settings.sanitized();
            if sanitized.composition.is_empty() {
                None
            } else {
                Some(sanitized.composition)
            }
        }
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => None,
    };
    let remote_sources = crate::core::sources::store::load_sources_raw(paths)
        .map(|file| crate::core::sources::export_backup(&file));
    let payload = SnapshotPayload {
        format: SNAPSHOT_FORMAT.to_string(),
        version: SNAPSHOT_VERSION,
        created_at: Utc::now().timestamp_millis(),
        app_version: app_version.to_string(),
        device_id: device_id.to_string(),
        profiles: items,
        global_overrides,
        composition,
        remote_sources,
        remote_snapshot_files: Vec::new(),
    };
    validate_snapshot(&payload)?;
    Ok(payload)
}

/// Local backup variant that also embeds referenced remote rule snapshots.
pub fn export_snapshot_local(
    paths: &AppPaths,
    device_id: &str,
    app_version: &str,
) -> Result<SnapshotPayload, String> {
    let mut payload = export_snapshot(paths, device_id, app_version)?;
    attach_remote_snapshots(paths, &mut payload)?;
    validate_snapshot(&payload)?;
    Ok(payload)
}

pub fn is_valid_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !id.contains("..")
}

fn is_valid_device_id(id: &str) -> bool {
    id.len() >= 4
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn validate_snapshot(payload: &SnapshotPayload) -> Result<(), String> {
    if payload.format != SNAPSHOT_FORMAT && payload.format != LEGACY_SNAPSHOT_FORMAT {
        return Err(t!("core.snapshot.unsupportedBackupFile"));
    }
    if payload.version > SNAPSHOT_VERSION {
        return Err(t!(
            "core.snapshot.backupFromNewerVersion",
            arg0 = payload.version
        ));
    }
    if payload.version < MIN_SUPPORTED_SNAPSHOT_VERSION {
        return Err(t!(
            "core.snapshot.unsupportedBackupVersion",
            arg0 = payload.version
        ));
    }
    if !is_valid_device_id(&payload.device_id) {
        return Err(t!("core.snapshot.backupInvalidDeviceId"));
    }
    if payload.created_at <= 0 {
        return Err(t!("core.snapshot.backupInvalidTimestamp"));
    }
    if payload.profiles.len() > MAX_PROFILES {
        return Err(t!(
            "core.snapshot.backupTooManyProfiles",
            MAX_PROFILES = MAX_PROFILES
        ));
    }
    let mut ids = HashSet::new();
    let mut total_yaml_bytes = 0usize;
    for profile in &payload.profiles {
        if !is_valid_profile_id(&profile.id) {
            return Err(t!(
                "core.snapshot.backupInvalidProfileId",
                arg0 = profile.id
            ));
        }
        if !ids.insert(profile.id.as_str()) {
            return Err(t!(
                "core.snapshot.backupDuplicateProfileId",
                arg0 = profile.id
            ));
        }
        if profile.name.trim().is_empty() {
            return Err(t!("core.snapshot.backupUnnamedProfile"));
        }
        if profile.profile_type != "local" && profile.profile_type != "remote" {
            return Err(t!(
                "core.snapshot.backupInvalidProfileType",
                arg0 = profile.profile_type
            ));
        }
        if profile.profile_type == "remote" {
            let url = profile
                .url
                .as_deref()
                .filter(|url| !url.trim().is_empty())
                .ok_or_else(|| t!("core.snapshot.remoteProfileMissingUrl", arg0 = profile.name))?;
            profile_store::validate_remote_url_legacy(url).map_err(|e| {
                t!(
                    "core.snapshot.remoteProfileInvalidUrl",
                    arg0 = profile.name,
                    e = e
                )
            })?;
        }
        profile_store::validate_profile_headers(&profile.headers).map_err(|e| {
            t!(
                "core.snapshot.profileInvalidHeaders",
                arg0 = profile.name,
                e = e
            )
        })?;
        let yaml_bytes = profile.yaml.len();
        if yaml_bytes > MAX_PROFILE_YAML_BYTES {
            return Err(t!("core.snapshot.profileTooLarge", arg0 = profile.name));
        }
        total_yaml_bytes = total_yaml_bytes.saturating_add(yaml_bytes);
        if total_yaml_bytes > MAX_TOTAL_YAML_BYTES {
            return Err(t!("core.snapshot.backupProfilesTotalTooLarge"));
        }
        let value: serde_yaml_ng::Value = serde_yaml_ng::from_str(&profile.yaml).map_err(|e| {
            t!(
                "core.snapshot.profileYamlInvalid",
                arg0 = profile.name,
                e = e
            )
        })?;
        if value.as_mapping().is_none() {
            return Err(t!(
                "core.snapshot.profileYamlRootNotObject",
                arg0 = profile.name
            ));
        }
    }
    if let Some(ref composition) = payload.composition {
        for source in &composition.sources {
            if !is_valid_profile_id(&source.profile_id) {
                return Err(t!(
                    "core.snapshot.backupInvalidProfileId",
                    arg0 = source.profile_id
                ));
            }
        }
    }
    if let Some(ref backup) = payload.remote_sources {
        if backup.sources.len() > crate::core::sources::MAX_SOURCES {
            return Err(t!(
                "core.snapshot.backupInvalidContent",
                e = "too many remote sources"
            ));
        }
        for source in &backup.sources {
            if !crate::core::sources::is_valid_source_id(&source.id) {
                return Err(t!(
                    "core.snapshot.backupInvalidContent",
                    e = format!("invalid remote source id {}", source.id)
                ));
            }
            crate::core::profile_store::validate_remote_url(&source.manifest_url).map_err(|e| {
                t!(
                    "core.snapshot.backupInvalidContent",
                    e = format!("invalid remote source URL: {e}")
                )
            })?;
        }
        if let Some(full) = backup.full_sources.as_deref() {
            if full.version != crate::core::sources::SOURCES_VERSION
                || full.sources.len() > crate::core::sources::MAX_SOURCES
            {
                return Err(t!(
                    "core.snapshot.backupInvalidContent",
                    e = "invalid full remote sources"
                ));
            }
            let file_map: std::collections::HashMap<&str, &str> = payload
                .remote_snapshot_files
                .iter()
                .map(|file| (file.path.as_str(), file.sha256.as_str()))
                .collect();
            for source in &full.sources {
                if !crate::core::sources::is_valid_source_id(&source.id) {
                    return Err(t!(
                        "core.snapshot.backupInvalidContent",
                        e = "invalid full remote source id"
                    ));
                }
                crate::core::profile_store::validate_remote_url(&source.manifest_url).map_err(
                    |e| {
                        t!(
                            "core.snapshot.backupInvalidContent",
                            e = format!("invalid full remote source URL: {e}")
                        )
                    },
                )?;
                for set in &source.sets {
                    crate::core::profile_store::validate_remote_url(&set.url).map_err(|e| {
                        t!(
                            "core.snapshot.backupInvalidContent",
                            e = format!("invalid full remote set URL: {e}")
                        )
                    })?;
                    for meta in [set.snapshot.as_ref(), set.previous.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        let expected = crate::core::sources::snapshot_rel_path(
                            &source.id,
                            &set.id,
                            &meta.sha256,
                            set.format,
                        );
                        if meta.path != expected
                            || file_map.get(meta.path.as_str()).copied()
                                != Some(meta.sha256.as_str())
                        {
                            return Err(t!(
                                "core.snapshot.backupInvalidContent",
                                e = "remote snapshot missing from local backup"
                            ));
                        }
                    }
                }
            }
        }
    }
    let mut total_snapshot_bytes = 0usize;
    for file in &payload.remote_snapshot_files {
        if !file.path.starts_with("sources/") || !is_safe_relative_snapshot_path(&file.path) {
            return Err(t!(
                "core.snapshot.backupInvalidContent",
                e = format!("unsafe remote snapshot path {}", file.path)
            ));
        }
        if !crate::core::sources::is_valid_sha256_hex(&file.sha256) {
            return Err(t!(
                "core.snapshot.backupInvalidContent",
                e = "invalid snapshot sha256"
            ));
        }
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(file.bytes_base64.as_bytes())
            .map_err(|e| t!("core.snapshot.backupInvalidContent", e = e.to_string()))?;
        if crate::core::sources::sha256_hex(&decoded) != file.sha256 {
            return Err(t!(
                "core.snapshot.backupInvalidContent",
                e = "snapshot sha mismatch"
            ));
        }
        total_snapshot_bytes = total_snapshot_bytes.saturating_add(decoded.len());
        if total_snapshot_bytes > 256 * 1024 * 1024 {
            return Err(t!("core.snapshot.backupContentTooLarge"));
        }
    }
    Ok(())
}

fn is_safe_relative_snapshot_path(path: &str) -> bool {
    let mut parts = path.split('/');
    let (Some("sources"), Some(source_id), Some(set_id), Some(file), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };
    if !crate::core::sources::is_valid_source_id(source_id)
        || !crate::core::sources::is_valid_identifier(set_id)
    {
        return false;
    }
    let Some((sha, ext)) = file.split_once('.') else {
        return false;
    };
    crate::core::sources::is_valid_sha256_hex(sha) && matches!(ext, "yaml" | "txt" | "mrs")
}

pub fn encode_snapshot(payload: &SnapshotPayload) -> Result<Vec<u8>, String> {
    validate_snapshot(payload)?;
    let json = serde_json::to_vec(payload)
        .map_err(|e| t!("core.snapshot.serializeBackupFailed", e = e))?;
    if json.len() > MAX_PLAINTEXT_BYTES {
        return Err(t!("core.snapshot.backupContentTooLarge"));
    }
    Ok(json)
}

pub fn decode_snapshot(bytes: &[u8]) -> Result<SnapshotPayload, String> {
    if bytes.is_empty() {
        return Err(t!("core.snapshot.backupFileEmpty"));
    }
    if bytes.len() > MAX_SNAPSHOT_FILE_BYTES {
        return Err(t!("backup.folder.backupFileTooLarge"));
    }
    let payload: SnapshotPayload = serde_json::from_slice(bytes)
        .map_err(|e| t!("core.snapshot.backupInvalidContent", e = e))?;
    validate_snapshot(&payload)?;
    Ok(payload)
}

#[cfg(test)]
pub fn snapshot_file_name(device_id: &str, created_at_ms: i64) -> String {
    snapshot_file_name_for(device_id, created_at_ms, false)
}

pub fn snapshot_file_name_for(device_id: &str, created_at_ms: i64, encrypted: bool) -> String {
    let timestamp = DateTime::<Utc>::from_timestamp_millis(created_at_ms)
        .unwrap_or_else(Utc::now)
        .format("%Y%m%dT%H%M%SZ");
    let revision = Uuid::new_v4().simple().to_string();
    let ext = if encrypted { "vantaenc" } else { "json" };
    format!(
        "{SNAPSHOT_FILE_PREFIX}{}_{}_{}.{}",
        device_id,
        timestamp,
        &revision[..8],
        ext
    )
}

pub fn parse_snapshot_file_name(name: &str) -> Option<SnapshotFileInfo> {
    let without_prefix = name
        .strip_prefix(SNAPSHOT_FILE_PREFIX)
        .or_else(|| name.strip_prefix(LEGACY_SNAPSHOT_FILE_PREFIX))?;
    let (stripped, encrypted) = if let Some(s) = without_prefix.strip_suffix(".vantaenc") {
        (s, true)
    } else if let Some(s) = without_prefix.strip_suffix(".json") {
        (s, false)
    } else {
        return None;
    };
    // Device IDs may contain underscores; timestamp and revision never do.
    let (rest, revision) = stripped.rsplit_once('_')?;
    let (device_id, timestamp) = rest.rsplit_once('_')?;
    if !is_valid_device_id(device_id)
        || revision.len() < 4
        || revision.len() > 32
        || !revision.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let parsed = NaiveDateTime::parse_from_str(timestamp, "%Y%m%dT%H%M%SZ").ok()?;
    let created_at = parsed.and_utc().timestamp_millis();
    Some(SnapshotFileInfo {
        file_name: name.to_string(),
        device_id: device_id.to_string(),
        created_at,
        revision: revision.to_string(),
        encrypted,
    })
}

pub fn build_restore_preview(
    paths: &AppPaths,
    file_name: &str,
    payload: &SnapshotPayload,
    overwrite_existing: bool,
) -> RestorePreview {
    let existing: HashSet<String> = profile_store::load_profiles(paths)
        .into_iter()
        .map(|profile| profile.id)
        .collect();
    let profiles = payload
        .profiles
        .iter()
        .map(|profile| {
            let exists = existing.contains(&profile.id);
            let action = if !exists {
                "add"
            } else if overwrite_existing {
                "overwrite"
            } else {
                "skip"
            };
            RestoreProfilePreview {
                id: profile.id.clone(),
                name: profile.name.clone(),
                profile_type: profile.profile_type.clone(),
                action: action.to_string(),
            }
        })
        .collect();
    RestorePreview {
        file_name: file_name.to_string(),
        device_id: payload.device_id.clone(),
        created_at: payload.created_at,
        app_version: payload.app_version.clone(),
        overwrite_existing,
        profiles,
        diagnostics: Vec::new(),
    }
}

/// Apply a snapshot as an additive restore. Local-only profiles are never deleted.
/// Existing profiles are only modified when `overwrite` is true.
#[cfg(test)]
pub fn apply_restore_merge(
    paths: &AppPaths,
    payload: &SnapshotPayload,
    overwrite: bool,
) -> Result<ApplyOutcome, String> {
    apply_restore_merge_with_overrides(
        paths,
        payload,
        overwrite,
        match payload.global_overrides.as_ref() {
            Some(SnapshotOverrides::V2(v2)) => Some(v2),
            _ => None,
        },
    )
}

pub fn apply_restore_merge_with_overrides(
    paths: &AppPaths,
    payload: &SnapshotPayload,
    overwrite: bool,
    resolved_v2_overrides: Option<&OverrideFileV2>,
) -> Result<ApplyOutcome, String> {
    validate_snapshot(payload)?;
    let mut profiles = profile_store::load_profiles(paths);
    let existing: HashSet<String> = profiles.iter().map(|profile| profile.id.clone()).collect();
    let mut applied = Vec::new();
    let mut additions: Vec<ProfileMeta> = Vec::new();
    let mut skipped = 0usize;

    for item in &payload.profiles {
        let exists = existing.contains(&item.id);
        if exists && !overwrite {
            skipped += 1;
            continue;
        }
        profile_store::write_profile_yaml(paths, &item.id, &item.yaml)?;
        let meta = snapshot_profile_to_meta(item);
        if let Some(index) = profiles.iter().position(|profile| profile.id == item.id) {
            profiles[index] = meta;
        } else {
            additions.push(meta);
        }
        applied.push(item.id.clone());
    }

    for meta in additions.into_iter().rev() {
        profiles.insert(0, meta);
    }
    profile_store::save_profiles(paths, &profiles)?;
    if let Some(global_overrides) = resolved_v2_overrides {
        if overwrite || !paths.overrides_file.exists() {
            profile_store::save_global_overrides(paths, global_overrides)?;
        }
    }
    apply_remote_sources_snapshot(paths, payload, overwrite)?;
    Ok(ApplyOutcome { applied, skipped })
}

fn atomic_write_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or_else(|| {
        t!(
            "core.snapshot.backupInvalidContent",
            e = "invalid snapshot path"
        )
    })?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".snapshot.{}", uuid::Uuid::new_v4().simple()));
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

pub fn apply_remote_sources_snapshot(
    paths: &AppPaths,
    payload: &SnapshotPayload,
    overwrite: bool,
) -> Result<(), String> {
    if !(overwrite || !paths.sources_file.exists()) {
        return Ok(());
    }
    for file in &payload.remote_snapshot_files {
        if !file.path.starts_with("sources/") || !is_safe_relative_snapshot_path(&file.path) {
            return Err(t!(
                "core.snapshot.backupInvalidContent",
                e = "unsafe snapshot path"
            ));
        }
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(file.bytes_base64.as_bytes())
            .map_err(|e| t!("core.snapshot.backupInvalidContent", e = e.to_string()))?;
        if crate::core::sources::sha256_hex(&bytes) != file.sha256 {
            return Err(t!(
                "core.snapshot.backupInvalidContent",
                e = "snapshot sha mismatch"
            ));
        }
        let dest = paths.root.join(&file.path);
        atomic_write_bytes(&dest, &bytes)?;
    }
    if let Some(ref backup) = payload.remote_sources {
        let file = crate::core::sources::import_backup(backup);
        crate::core::sources::store::save_sources(paths, &file)?;
    }
    Ok(())
}

/// Replace local profile state with a previously captured safety snapshot.
/// Used only for restore rollback and crash recovery.
pub fn apply_full_snapshot(paths: &AppPaths, payload: &SnapshotPayload) -> Result<(), String> {
    validate_snapshot(payload)?;
    let ids: HashSet<&str> = payload.profiles.iter().map(|p| p.id.as_str()).collect();
    for item in &payload.profiles {
        profile_store::write_profile_yaml(paths, &item.id, &item.yaml)?;
    }
    if let Ok(entries) = fs::read_dir(&paths.profiles_dir) {
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            if let Some(id) = file_name.strip_suffix(".yaml") {
                if !ids.contains(id) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    let profiles: Vec<ProfileMeta> = payload
        .profiles
        .iter()
        .map(snapshot_profile_to_meta)
        .collect();
    profile_store::save_profiles(paths, &profiles)?;
    write_global_overrides_or_remove(paths, payload.global_overrides.as_ref())?;
    restore_composition_from_payload(paths, payload)?;
    apply_remote_sources_snapshot(paths, payload, true)?;
    Ok(())
}

/// Restore only the composition slice of `settings.json` from a snapshot
/// payload, leaving unrelated settings (including pending legacy migration
/// state) untouched. Used by full-restore rollback and crash recovery.
pub(crate) fn restore_composition_from_payload(
    paths: &AppPaths,
    payload: &SnapshotPayload,
) -> Result<(), String> {
    let composition = payload.composition.clone().unwrap_or_default();
    let mut settings = match profile_store::load_settings_outcome(paths) {
        LoadOutcome::Ok(settings)
        | LoadOutcome::Recovered {
            value: settings, ..
        } => settings,
        LoadOutcome::Missing => {
            let mut settings = crate::core::models::AppSettings::default();
            settings.set_composition(composition);
            return profile_store::save_settings(paths, &settings);
        }
        LoadOutcome::Corrupt { err, .. } => return Err(err),
    };
    settings.set_composition(composition);
    profile_store::save_settings(paths, &settings)
}

fn write_global_overrides_or_remove(
    paths: &AppPaths,
    overrides: Option<&SnapshotOverrides>,
) -> Result<(), String> {
    match overrides {
        Some(SnapshotOverrides::V2(overrides)) => {
            profile_store::save_global_overrides(paths, overrides)
        }
        // A legacy V1 safety snapshot is restored verbatim as legacy V1 JSON so
        // a rollback never silently discards the user's pre-migration overrides.
        Some(SnapshotOverrides::V1(v1)) => {
            let json = serde_json::to_string(v1).map_err(|e| {
                t!(
                    "core.storage.serializeFailed",
                    arg0 = "overrides.json",
                    e = e
                )
            })?;
            atomic_write_text(&paths.overrides_file, &json, false)
        }
        None => {
            for path in [
                paths.overrides_file.clone(),
                paths.root.join("overrides.json.bak"),
            ] {
                remove_file_if_exists(&path)?;
            }
            Ok(())
        }
    }
}

fn remove_file_if_exists(path: &std::path::Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("failed to remove {}: {err}", path.display())),
    }
}

fn snapshot_profile_to_meta(profile: &SnapshotProfile) -> ProfileMeta {
    let (node_count, rule_count) = count_yaml_entities(&profile.yaml);
    ProfileMeta {
        id: profile.id.clone(),
        name: profile.name.clone(),
        url: profile.url.clone(),
        headers: profile.headers.clone(),
        fetch_mode: crate::core::models::ProfileFetchMode::default(),
        profile_type: profile.profile_type.clone(),
        updated_at: if profile.updated_at > 0 {
            profile.updated_at
        } else {
            Utc::now().timestamp_millis()
        },
        used_bytes: 0,
        total_bytes: 0,
        expire_at: None,
        node_count,
        rule_count,
        has_previous_version: false,
    }
}

fn is_safe_backup_file_name(name: &str, prefix: &str) -> bool {
    name.starts_with(prefix)
        && name.ends_with(".json")
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn is_safe_local_backup_name(name: &str) -> bool {
    is_safe_backup_file_name(name, "local-backup_")
}

fn attach_remote_snapshots(paths: &AppPaths, payload: &mut SnapshotPayload) -> Result<(), String> {
    if !payload.remote_snapshot_files.is_empty() {
        return Ok(());
    }
    let Some(file) = crate::core::sources::store::load_sources_raw(paths) else {
        return Ok(());
    };
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for source in &file.sources {
        for set in &source.sets {
            for meta in [set.snapshot.as_ref(), set.previous.as_ref()]
                .into_iter()
                .flatten()
            {
                if !seen.insert(meta.path.clone()) {
                    continue;
                }
                let abs = paths.root.join(&meta.path);
                let Ok(bytes) = fs::read(&abs) else {
                    continue;
                };
                if crate::core::sources::sha256_hex(&bytes) != meta.sha256 {
                    continue;
                }
                use base64::Engine as _;
                files.push(RemoteSnapshotFile {
                    path: meta.path.clone(),
                    sha256: meta.sha256.clone(),
                    bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
                });
            }
        }
    }
    if !files.is_empty() {
        payload.remote_sources = Some(crate::core::sources::SourcesBackup {
            sources: crate::core::sources::export_backup(&file).sources,
            full_sources: Some(Box::new(file)),
        });
    }
    payload.remote_snapshot_files = files;
    Ok(())
}

pub fn write_local_safety_backup(
    paths: &AppPaths,
    payload: &SnapshotPayload,
) -> Result<String, String> {
    let mut payload = payload.clone();
    attach_remote_snapshots(paths, &mut payload)?;
    validate_snapshot(&payload)?;
    fs::create_dir_all(&paths.local_backup_dir)
        .map_err(|e| t!("core.snapshot.createSafetyCopyDirFailed", e = e))?;
    let timestamp = Utc::now().format("%Y%m%dT%H%M%SZ");
    let revision = Uuid::new_v4().simple().to_string();
    let file_name = format!("local-backup_{}_{}.json", timestamp, &revision[..8]);
    let json = serde_json::to_string_pretty(&payload)
        .map_err(|e| t!("core.snapshot.serializeSafetyCopyFailed", e = e))?;
    atomic_write_text(&paths.local_backup_dir.join(&file_name), &json, true)?;
    prune_local_backups(paths, LOCAL_SAFETY_BACKUP_KEEP, is_safe_local_backup_name);
    Ok(file_name)
}

/// Local-only backup written before app/core upgrades. Unlike WebDAV snapshots
/// this also captures `settings.json` (including the controller secret) and is
/// stored with `0600` permissions inside the app data directory.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreUpgradeBackup {
    pub created_at: i64,
    pub reason: String,
    pub app_version: String,
    pub settings: Option<serde_json::Value>,
    pub snapshot: SnapshotPayload,
}

fn is_pre_upgrade_name(name: &str) -> bool {
    is_safe_backup_file_name(name, "pre-upgrade_")
}

pub fn write_pre_upgrade_backup(
    paths: &AppPaths,
    reason: &str,
    payload: &SnapshotPayload,
) -> Result<String, String> {
    let mut payload = payload.clone();
    attach_remote_snapshots(paths, &mut payload)?;
    validate_snapshot(&payload)?;
    fs::create_dir_all(&paths.local_backup_dir)
        .map_err(|e| t!("core.snapshot.createLocalBackupDirFailed", e = e))?;
    let settings = fs::read_to_string(&paths.settings_file)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok());
    let backup = PreUpgradeBackup {
        created_at: Utc::now().timestamp_millis(),
        reason: reason.to_string(),
        app_version: app_version(),
        settings,
        snapshot: payload.clone(),
    };
    let timestamp = Utc::now().format("%Y%m%dT%H%M%SZ");
    let revision = Uuid::new_v4().simple().to_string();
    let file_name = format!("pre-upgrade_{}_{}.json", timestamp, &revision[..8]);
    let json = serde_json::to_string_pretty(&backup)
        .map_err(|e| t!("core.snapshot.serializePreUpgradeBackupFailed", e = e))?;
    atomic_write_text(&paths.local_backup_dir.join(&file_name), &json, true)?;
    prune_local_backups(paths, PRE_UPGRADE_KEEP, is_pre_upgrade_name);
    Ok(file_name)
}

fn prune_local_backups(paths: &AppPaths, keep: usize, is_backup_name: fn(&str) -> bool) {
    let Ok(entries) = fs::read_dir(&paths.local_backup_dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| is_backup_name(name))
        .collect();
    names.sort();
    let remove_count = names.len().saturating_sub(keep);
    for name in names.into_iter().take(remove_count) {
        let _ = fs::remove_file(paths.local_backup_dir.join(name));
    }
}

pub fn read_local_safety_backup(
    paths: &AppPaths,
    file_name: &str,
) -> Result<SnapshotPayload, String> {
    if !is_safe_local_backup_name(file_name) {
        return Err(t!("core.snapshot.invalidSafetyCopyName"));
    }
    let raw = fs::read_to_string(paths.local_backup_dir.join(file_name))
        .map_err(|e| t!("core.snapshot.readSafetyCopyFailed", e = e))?;
    let payload: SnapshotPayload = serde_json::from_str(&raw)
        .map_err(|e| t!("core.snapshot.invalidSafetyCopyFormat", e = e))?;
    validate_snapshot(&payload)?;
    Ok(payload)
}

pub fn write_restore_journal(paths: &AppPaths, safety_backup_file: &str) -> Result<(), String> {
    if !is_safe_local_backup_name(safety_backup_file) {
        return Err(t!("core.snapshot.invalidSafetyCopyName"));
    }
    let journal = RestoreJournal {
        safety_backup_file: safety_backup_file.to_string(),
        started_at: Utc::now().timestamp_millis(),
    };
    let json = serde_json::to_string_pretty(&journal)
        .map_err(|e| t!("core.snapshot.serializeRestoreJournalFailed", e = e))?;
    atomic_write_text(&paths.restore_journal_file, &json, true)
}

pub fn clear_restore_journal(paths: &AppPaths) -> Result<(), String> {
    match fs::remove_file(&paths.restore_journal_file) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "failed to remove restore journal {}: {err}",
            paths.restore_journal_file.display()
        )),
    }
}

/// Called at startup before profiles/overrides are loaded. If a previous restore was interrupted,
/// roll the local profile state back to the safety snapshot that was captured before it started.
pub fn recover_incomplete_restore(paths: &AppPaths) -> Result<Option<String>, String> {
    if !paths.restore_journal_file.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&paths.restore_journal_file)
        .map_err(|e| t!("core.snapshot.readRestoreJournalFailed", e = e))?;
    let journal: RestoreJournal =
        serde_json::from_str(&raw).map_err(|e| t!("core.snapshot.invalidRestoreJournal", e = e))?;
    let payload = read_local_safety_backup(paths, &journal.safety_backup_file)?;
    apply_full_snapshot(paths, &payload)?;
    clear_restore_journal(paths)?;
    Ok(Some(journal.safety_backup_file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload() -> SnapshotPayload {
        SnapshotPayload {
            format: SNAPSHOT_FORMAT.to_string(),
            version: SNAPSHOT_VERSION,
            created_at: Utc::now().timestamp_millis(),
            app_version: "0.1.0".to_string(),
            device_id: "deviceabc123".to_string(),
            profiles: vec![SnapshotProfile {
                id: "prof-test".to_string(),
                name: "测试订阅".to_string(),
                url: None,
                headers: BTreeMap::new(),
                profile_type: "local".to_string(),
                updated_at: 1,
                yaml: "proxies: []\nrules:\n  - MATCH,DIRECT\n".to_string(),
            }],
            global_overrides: None,
            composition: None,
            remote_sources: None,
            remote_snapshot_files: Vec::new(),
        }
    }

    #[test]
    fn export_snapshot_preserves_unmigrated_legacy_v1_overrides() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-legacy-v1-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        std::fs::create_dir_all(&paths.root).unwrap();
        std::fs::write(
            &paths.overrides_file,
            r#"{"groups":[],"rules":[{"id":"r1","condition":"MATCH","target":{"kind":"mainGroup"},"enabled":true}]}"#,
        )
        .unwrap();
        let payload = export_snapshot(&paths, "deviceabc123", "0.4.0").unwrap();
        assert!(matches!(
            payload.global_overrides,
            Some(SnapshotOverrides::V1(_))
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pre_upgrade_backup_captures_settings_and_snapshot() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-pre-upgrade-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        fs::write(&paths.settings_file, r#"{"mixedPort":7897}"#).unwrap();
        let payload = sample_payload();

        let name = write_pre_upgrade_backup(&paths, "app-update", &payload).unwrap();
        assert!(is_pre_upgrade_name(&name));
        let raw = fs::read_to_string(paths.local_backup_dir.join(&name)).unwrap();
        let backup: PreUpgradeBackup = serde_json::from_str(&raw).unwrap();
        assert_eq!(backup.reason, "app-update");
        assert_eq!(backup.settings.unwrap()["mixedPort"], 7897);
        assert_eq!(backup.snapshot.profiles.len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn encode_decode_roundtrip_and_rejects_corruption() {
        let payload = sample_payload();
        let encoded = encode_snapshot(&payload).unwrap();
        let decoded = decode_snapshot(&encoded).unwrap();
        assert_eq!(decoded.profiles.len(), 1);
        assert_eq!(decoded.profiles[0].yaml, payload.profiles[0].yaml);
        assert!(decode_snapshot(b"not a snapshot").is_err());
    }

    #[test]
    fn newer_schema_is_rejected() {
        let mut payload = sample_payload();
        payload.version = SNAPSHOT_VERSION + 1;
        assert!(validate_snapshot(&payload).is_err());
    }

    #[test]
    fn invalid_profile_ids_are_rejected() {
        for id in ["../escape", "a/b", "", "a..b"] {
            let mut payload = sample_payload();
            payload.profiles[0].id = id.to_string();
            assert!(
                validate_snapshot(&payload).is_err(),
                "id should be rejected: {id}"
            );
        }
    }

    #[test]
    fn rejects_remote_profile_with_invalid_url_or_headers() {
        let mut payload = sample_payload();
        payload.profiles[0].profile_type = "remote".to_string();
        payload.profiles[0].url = Some("file:///etc/passwd".to_string());
        assert!(validate_snapshot(&payload).is_err());

        payload.profiles[0].url = Some("https://example.com/sub".to_string());
        assert!(validate_snapshot(&payload).is_ok());

        payload.profiles[0].url = Some("http://example.com/sub".to_string());
        assert!(validate_snapshot(&payload).is_ok());
        payload.profiles[0].url = Some("http://127.0.0.1/sub".to_string());
        assert!(validate_snapshot(&payload).is_err());
        payload.profiles[0].url = Some("https://example.com/sub".to_string());

        payload.profiles[0]
            .headers
            .insert("X-Bad".to_string(), "line1\r\nline2".to_string());
        assert!(validate_snapshot(&payload).is_err());
    }

    #[test]
    fn snapshot_file_name_roundtrip() {
        let now = Utc::now().timestamp_millis() / 1000 * 1000;
        let name = snapshot_file_name("deviceabc123", now);
        let parsed = parse_snapshot_file_name(&name).expect("parseable");
        assert_eq!(parsed.device_id, "deviceabc123");
        assert_eq!(parsed.created_at, now);
        assert!(parse_snapshot_file_name(
            "../vanta-backup_deviceabc123_20260101T000000Z_abcd.json"
        )
        .is_none());
    }

    #[test]
    fn snapshot_file_name_supports_underscore_in_device_id() {
        let now = Utc::now().timestamp_millis() / 1000 * 1000;
        let name = snapshot_file_name("my_device_01", now);
        let parsed = parse_snapshot_file_name(&name).expect("parseable");
        assert_eq!(parsed.device_id, "my_device_01");
        assert_eq!(parsed.created_at, now);
    }

    #[test]
    fn restore_merge_does_not_delete_local_or_overwrite_by_default() {
        let root =
            std::env::temp_dir().join(format!("vanta-snapshot-test-{}", Uuid::new_v4().simple()));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let local_meta = ProfileMeta {
            id: "prof-local".to_string(),
            name: "本地".to_string(),
            url: None,
            headers: BTreeMap::new(),
            fetch_mode: crate::core::models::ProfileFetchMode::default(),
            profile_type: "local".to_string(),
            updated_at: 1,
            used_bytes: 0,
            total_bytes: 0,
            expire_at: None,
            node_count: 0,
            rule_count: 0,
            has_previous_version: false,
        };
        profile_store::write_profile_yaml(&paths, "prof-local", "proxies: []\n").unwrap();
        profile_store::save_profiles(&paths, &[local_meta]).unwrap();

        let mut payload = sample_payload();
        let outcome = apply_restore_merge(&paths, &payload, false).unwrap();
        assert_eq!(outcome.applied, vec!["prof-test".to_string()]);
        assert_eq!(profile_store::load_profiles(&paths).len(), 2);

        // A second restore with the same id is skipped unless overwrite is requested.
        payload.profiles[0].yaml = "proxies: []\nrules: []\n".to_string();
        let skipped = apply_restore_merge(&paths, &payload, false).unwrap();
        assert_eq!(skipped.applied.len(), 0);
        assert_eq!(skipped.skipped, 1);
        assert!(profile_store::read_profile_yaml(&paths, "prof-test")
            .unwrap()
            .contains("MATCH,DIRECT"));

        let overwritten = apply_restore_merge(&paths, &payload, true).unwrap();
        assert_eq!(overwritten.applied.len(), 1);
        assert_eq!(
            profile_store::read_profile_yaml(&paths, "prof-test").unwrap(),
            payload.profiles[0].yaml
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn incomplete_restore_is_rolled_back_on_startup() {
        let root =
            std::env::temp_dir().join(format!("vanta-snapshot-test-{}", Uuid::new_v4().simple()));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        profile_store::write_profile_yaml(&paths, "prof-test", "proxies: []\n").unwrap();
        profile_store::save_profiles(
            &paths,
            &[ProfileMeta {
                id: "prof-test".to_string(),
                name: "原始订阅".to_string(),
                url: None,
                headers: BTreeMap::new(),
                fetch_mode: crate::core::models::ProfileFetchMode::default(),
                profile_type: "local".to_string(),
                updated_at: 1,
                used_bytes: 0,
                total_bytes: 0,
                expire_at: None,
                node_count: 0,
                rule_count: 0,
                has_previous_version: false,
            }],
        )
        .unwrap();
        let safety = export_snapshot(&paths, "deviceabc123", "0.1.0").unwrap();
        let safety_backup_file = write_local_safety_backup(&paths, &safety).unwrap();
        write_restore_journal(&paths, &safety_backup_file).unwrap();

        let mut payload = sample_payload();
        payload.profiles[0].yaml = "proxies: []\nrules: []\n".to_string();
        apply_restore_merge(&paths, &payload, true).unwrap();

        let recovered = recover_incomplete_restore(&paths).unwrap();
        assert_eq!(recovered.as_deref(), Some(safety_backup_file.as_str()));
        assert_eq!(
            profile_store::read_profile_yaml(&paths, "prof-test").unwrap(),
            "proxies: []\n"
        );
        assert!(!paths.restore_journal_file.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn v3_snapshot_roundtrips_v2_overrides_and_reads_legacy_v2() {
        use crate::core::models::{
            CompositionSource, CompositionSourceMode, Rule, TargetRef, OVERRIDES_VERSION_V2,
        };

        let mut modern = sample_payload();
        modern.global_overrides = Some(SnapshotOverrides::V2(OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![],
            rules: vec![Rule {
                id: "rule-12345678".into(),
                condition: "DOMAIN-SUFFIX,example.com".into(),
                target: TargetRef::Builtin {
                    name: "DIRECT".into(),
                },
                modifiers: vec!["no-resolve".into()],
                enabled: true,
                note: None,
            }],
        }));
        modern.composition = Some(ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: "prof-test".into(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        });
        let encoded = encode_snapshot(&modern).unwrap();
        let decoded = decode_snapshot(&encoded).unwrap();
        assert_eq!(decoded.version, SNAPSHOT_VERSION);
        assert_eq!(decoded.global_overrides, modern.global_overrides);
        assert_eq!(decoded.composition, modern.composition);

        // Legacy v2 snapshot with v1 overrides is still readable as SnapshotOverrides::V1.
        let legacy_v2_json = serde_json::json!({
            "format": SNAPSHOT_FORMAT,
            "version": 2,
            "createdAt": 1700000000000i64,
            "appVersion": "0.4.0",
            "deviceId": "devlegacy01",
            "profiles": [],
            "globalOverrides": {
                "groups": [],
                "rules": [{
                    "id": "r1",
                    "condition": "DOMAIN-SUFFIX,example.com",
                    "target": { "kind": "literal", "name": "DIRECT" },
                    "modifiers": [],
                    "enabled": true,
                    "note": ""
                }]
            }
        });
        let decoded_v2 = decode_snapshot(&serde_json::to_vec(&legacy_v2_json).unwrap()).unwrap();
        assert_eq!(decoded_v2.version, 2);
        assert!(matches!(
            decoded_v2.global_overrides,
            Some(SnapshotOverrides::V1(_))
        ));

        let legacy_json = serde_json::json!({
            "format": SNAPSHOT_FORMAT,
            "version": 1,
            "createdAt": 1700000000000i64,
            "appVersion": "0.4.0",
            "deviceId": "devlegacy01",
            "profiles": []
        });
        assert!(decode_snapshot(&serde_json::to_vec(&legacy_json).unwrap()).is_err());
    }

    fn legacy_v1_overrides() -> LegacyOverrideConfigV1 {
        use crate::core::models::{LegacyCustomRuleOverrideV1, LegacyRuleTargetV1};
        LegacyOverrideConfigV1 {
            groups: Vec::new(),
            rules: vec![LegacyCustomRuleOverrideV1 {
                id: "legacy-rule-1".to_string(),
                condition: "DOMAIN-SUFFIX,example.com".to_string(),
                target: LegacyRuleTargetV1::Literal {
                    name: "DIRECT".to_string(),
                },
                modifiers: vec!["no-resolve".to_string()],
                enabled: true,
                note: "preserved through rollback".to_string(),
            }],
        }
    }

    #[test]
    fn full_snapshot_restores_legacy_v1_overrides_without_deleting_them() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-v1-rollback-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        fs::create_dir_all(&paths.root).unwrap();
        // State written by the interrupted restore: v2 overrides plus their `.bak`.
        profile_store::save_global_overrides(&paths, &OverrideFileV2::default()).unwrap();
        fs::write(paths.root.join("overrides.json.bak"), r#"{"version":2}"#).unwrap();

        let legacy = legacy_v1_overrides();
        let mut payload = sample_payload();
        payload.global_overrides = Some(SnapshotOverrides::V1(legacy.clone()));
        apply_full_snapshot(&paths, &payload).unwrap();

        assert!(paths.overrides_file.exists());
        let raw = fs::read_to_string(&paths.overrides_file).unwrap();
        let parsed: LegacyOverrideConfigV1 = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, legacy);
        match profile_store::load_global_overrides_disk_outcome(&paths) {
            profile_store::OverridesDiskOutcome::LegacyV1 { config, .. } => {
                assert_eq!(config, legacy)
            }
            other => panic!("expected legacy v1 overrides, got {other:?}"),
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn full_snapshot_without_overrides_removes_primary_and_backup() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-no-overrides-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        profile_store::save_global_overrides(&paths, &OverrideFileV2::default()).unwrap();
        fs::write(paths.root.join("overrides.json.bak"), "{}").unwrap();

        let payload = sample_payload();
        assert!(payload.global_overrides.is_none());
        apply_full_snapshot(&paths, &payload).unwrap();
        assert!(!paths.overrides_file.exists());
        assert!(!paths.root.join("overrides.json.bak").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_full_snapshot_restore_keeps_existing_overrides() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-failed-restore-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let existing = legacy_v1_overrides();
        let raw_existing = serde_json::to_string(&existing).unwrap();
        fs::write(&paths.overrides_file, &raw_existing).unwrap();

        let mut invalid = sample_payload();
        invalid.version = SNAPSHOT_VERSION + 1;
        invalid.global_overrides = None;
        assert!(apply_full_snapshot(&paths, &invalid).is_err());
        assert_eq!(
            fs::read_to_string(&paths.overrides_file).unwrap(),
            raw_existing
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn crash_recovery_restores_safety_composition_and_preserves_other_settings() {
        use crate::core::models::{CompositionSource, CompositionSourceMode, ProfileComposition};

        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-composition-recovery-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();

        let old_profile = SnapshotProfile {
            id: "prof-old".to_string(),
            name: "旧订阅".to_string(),
            url: None,
            headers: BTreeMap::new(),
            profile_type: "local".to_string(),
            updated_at: 1,
            yaml: "proxies: []\nrules:\n  - MATCH,DIRECT\n".to_string(),
        };
        let new_profile = SnapshotProfile {
            id: "prof-new".to_string(),
            name: "新订阅".to_string(),
            url: None,
            headers: BTreeMap::new(),
            profile_type: "local".to_string(),
            updated_at: 2,
            yaml: "proxies: []\nrules:\n  - MATCH,REJECT\n".to_string(),
        };
        let old_composition = ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: "prof-old".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        };
        let new_composition = ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: "prof-new".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        };
        let safety_payload = SnapshotPayload {
            format: SNAPSHOT_FORMAT.to_string(),
            version: SNAPSHOT_VERSION,
            created_at: Utc::now().timestamp_millis(),
            app_version: "0.4.1".to_string(),
            device_id: "deviceabc123".to_string(),
            profiles: vec![old_profile.clone()],
            global_overrides: Some(SnapshotOverrides::V1(legacy_v1_overrides())),
            composition: Some(old_composition.clone()),
            remote_sources: None,
            remote_snapshot_files: Vec::new(),
        };
        profile_store::write_profile_yaml(&paths, "prof-old", &old_profile.yaml).unwrap();
        profile_store::save_profiles(&paths, &[snapshot_profile_to_meta(&old_profile)]).unwrap();
        let mut settings = crate::core::models::AppSettings::default();
        settings.mixed_port = 19999;
        settings.set_composition(old_composition.clone());
        profile_store::save_settings(&paths, &settings).unwrap();

        let safety_file = write_local_safety_backup(&paths, &safety_payload).unwrap();
        write_restore_journal(&paths, &safety_file).unwrap();

        // Simulate a crash after the new profile/composition were written.
        profile_store::write_profile_yaml(&paths, "prof-new", &new_profile.yaml).unwrap();
        profile_store::save_profiles(&paths, &[snapshot_profile_to_meta(&new_profile)]).unwrap();
        settings.set_composition(new_composition);
        profile_store::save_settings(&paths, &settings).unwrap();
        profile_store::save_global_overrides(&paths, &OverrideFileV2::default()).unwrap();

        let recovered = recover_incomplete_restore(&paths).unwrap();
        assert_eq!(recovered.as_deref(), Some(safety_file.as_str()));
        let restored_settings = match profile_store::load_settings_outcome(&paths) {
            LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => value,
            other => panic!("expected restorable settings, got {other:?}"),
        };
        assert_eq!(restored_settings.composition, old_composition);
        assert_eq!(
            restored_settings.active_profile_id.as_deref(),
            Some("prof-old")
        );
        assert_eq!(restored_settings.mixed_port, 19999);
        assert_eq!(
            profile_store::load_profiles(&paths)
                .into_iter()
                .map(|meta| meta.id)
                .collect::<Vec<_>>(),
            vec!["prof-old".to_string()]
        );
        assert!(matches!(
            profile_store::load_global_overrides_disk_outcome(&paths),
            profile_store::OverridesDiskOutcome::LegacyV1 { .. }
        ));
        assert!(!paths.restore_journal_file.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn restore_composition_from_payload_uses_default_when_settings_missing() {
        use crate::core::models::{CompositionSource, CompositionSourceMode, ProfileComposition};
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-missing-settings-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let composition = ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: "prof-test".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        };
        let mut payload = sample_payload();
        payload.composition = Some(composition.clone());
        restore_composition_from_payload(&paths, &payload).unwrap();
        let settings = match profile_store::load_settings_outcome(&paths) {
            LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => value,
            other => panic!("expected saved default settings, got {other:?}"),
        };
        assert_eq!(settings.composition, composition);
        assert_eq!(settings.active_profile_id.as_deref(), Some("prof-test"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn restore_composition_from_payload_refuses_to_overwrite_corrupt_settings() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-corrupt-settings-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        fs::create_dir_all(&paths.root).unwrap();
        fs::write(&paths.settings_file, "{ not valid settings").unwrap();

        let payload = sample_payload();
        assert!(restore_composition_from_payload(&paths, &payload).is_err());
        assert!(!matches!(
            profile_store::load_settings_outcome(&paths),
            LoadOutcome::Ok(_)
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn clear_restore_journal_reports_removal_failure_and_accepts_missing() {
        let root = std::env::temp_dir().join(format!(
            "vanta-snapshot-journal-clear-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        clear_restore_journal(&paths).unwrap();

        // A non-empty directory at the journal path cannot be removed by remove_file.
        fs::create_dir_all(paths.restore_journal_file.join("blocker")).unwrap();
        assert!(clear_restore_journal(&paths).is_err());
        assert!(paths.restore_journal_file.is_dir());

        let _ = fs::remove_dir_all(root);
    }
}
