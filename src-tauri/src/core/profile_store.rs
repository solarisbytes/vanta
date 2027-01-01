use crate::core::config_engine::count_yaml_entities;
use crate::core::models::{AppSettings, ProfileFetchMode, ProfileMeta, UiState};
use crate::core::paths::AppPaths;
use crate::core::storage::{atomic_write_text, JsonFile, LoadOutcome};
use crate::t;
use chrono::Utc;
use reqwest::header::{HeaderName, HeaderValue};
use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ProfileUserInfo {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    pub expire_sec: Option<i64>,
}

/// Parse `Subscription-Userinfo` header: e.g. `upload=1024; download=2048; total=107374182400; expire=1790000000`
pub fn parse_profile_userinfo(header: &str) -> ProfileUserInfo {
    let mut info = ProfileUserInfo::default();
    for part in header.split(';') {
        let mut kv = part.trim().splitn(2, '=');
        let Some(k) = kv.next().map(|s| s.trim().to_ascii_lowercase()) else {
            continue;
        };
        let Some(v) = kv.next().map(str::trim) else {
            continue;
        };
        match k.as_str() {
            "upload" => {
                if let Ok(n) = v.parse::<u64>() {
                    info.upload = n;
                }
            }
            "download" => {
                if let Ok(n) = v.parse::<u64>() {
                    info.download = n;
                }
            }
            "total" => {
                if let Ok(n) = v.parse::<u64>() {
                    info.total = n;
                }
            }
            "expire" => {
                if let Ok(n) = v.parse::<i64>() {
                    if n > 0 {
                        info.expire_sec = Some(n);
                    }
                }
            }
            _ => {}
        }
    }
    info
}

pub fn load_settings_outcome(paths: &AppPaths) -> LoadOutcome<AppSettings> {
    JsonFile::secret(&paths.settings_file).load::<AppSettings>()
}

pub fn save_settings(paths: &AppPaths, settings: &AppSettings) -> Result<(), String> {
    JsonFile::secret(&paths.settings_file).save(settings)
}

pub fn load_ui_state(paths: &AppPaths) -> UiState {
    match JsonFile::standard(&paths.ui_state_file).load::<UiState>() {
        LoadOutcome::Ok(v) | LoadOutcome::Recovered { value: v, .. } => v.sanitized(),
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => UiState::default(),
    }
}

pub fn save_ui_state(paths: &AppPaths, state: &UiState) -> Result<(), String> {
    JsonFile::standard(&paths.ui_state_file).save(state)
}

pub(crate) fn validate_profile_id(id: &str) -> Result<(), String> {
    if crate::core::snapshot::is_valid_profile_id(id) {
        Ok(())
    } else {
        Err(t!("core.profile.invalidProfileId", id = id))
    }
}

use crate::core::models::{
    Diagnostic, LegacyOverrideConfigV1, OverrideFileV2, OVERRIDES_VERSION_V2,
};

#[derive(Debug)]
pub enum OverridesDiskOutcome {
    V2(OverrideFileV2),
    Missing,
    RecoveredV2 {
        value: OverrideFileV2,
        err: String,
    },
    LegacyV1 {
        config: LegacyOverrideConfigV1,
        raw_json: String,
    },
    UnsupportedVersion(u32),
    Corrupt {
        err: String,
        quarantined: Option<std::path::PathBuf>,
    },
}

pub fn load_global_overrides_disk_outcome(paths: &AppPaths) -> OverridesDiskOutcome {
    let bak_path = paths.root.join("overrides.json.bak");
    if paths.overrides_file.exists() {
        match fs::read_to_string(&paths.overrides_file) {
            Ok(raw) => match parse_overrides_raw(&raw) {
                Ok(ParsedOverrides::V2(v2)) => return OverridesDiskOutcome::V2(v2),
                Ok(ParsedOverrides::V1(config)) => {
                    return OverridesDiskOutcome::LegacyV1 {
                        config,
                        raw_json: raw,
                    };
                }
                Ok(ParsedOverrides::UnsupportedVersion(v)) => {
                    return OverridesDiskOutcome::UnsupportedVersion(v);
                }
                Err(primary_err) => {
                    let quarantined = {
                        let stamp = Utc::now().timestamp_millis();
                        let dest = paths.root.join(format!("overrides.json.corrupt.{stamp}"));
                        fs::rename(&paths.overrides_file, &dest).ok().map(|_| dest)
                    };
                    if bak_path.exists() {
                        if let Ok(bak_raw) = fs::read_to_string(&bak_path) {
                            match parse_overrides_raw(&bak_raw) {
                                Ok(ParsedOverrides::V2(v2)) => {
                                    let _ = save_global_overrides(paths, &v2);
                                    return OverridesDiskOutcome::RecoveredV2 {
                                        value: v2,
                                        err: primary_err,
                                    };
                                }
                                Ok(ParsedOverrides::V1(config)) => {
                                    return OverridesDiskOutcome::LegacyV1 {
                                        config,
                                        raw_json: bak_raw,
                                    };
                                }
                                _ => {}
                            }
                        }
                    }
                    return OverridesDiskOutcome::Corrupt {
                        err: primary_err,
                        quarantined,
                    };
                }
            },
            Err(err) => {
                return OverridesDiskOutcome::Corrupt {
                    err: err.to_string(),
                    quarantined: None,
                };
            }
        }
    }

    if bak_path.exists() {
        if let Ok(bak_raw) = fs::read_to_string(&bak_path) {
            match parse_overrides_raw(&bak_raw) {
                Ok(ParsedOverrides::V2(v2)) => {
                    let _ = save_global_overrides(paths, &v2);
                    return OverridesDiskOutcome::RecoveredV2 {
                        value: v2,
                        err: t!("core.profile.mainConfigRestoredFromBak"),
                    };
                }
                Ok(ParsedOverrides::V1(config)) => {
                    return OverridesDiskOutcome::LegacyV1 {
                        config,
                        raw_json: bak_raw,
                    };
                }
                _ => {}
            }
        }
    }

    OverridesDiskOutcome::Missing
}

enum ParsedOverrides {
    V2(OverrideFileV2),
    V1(LegacyOverrideConfigV1),
    UnsupportedVersion(u32),
}

fn parse_overrides_raw(raw: &str) -> Result<ParsedOverrides, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("JSON parse error: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "overrides root must be a JSON object".to_string())?;
    match obj.get("version") {
        None => {
            let v1: LegacyOverrideConfigV1 = serde_json::from_value(value)
                .map_err(|e| format!("invalid legacy v1 overrides: {e}"))?;
            Ok(ParsedOverrides::V1(v1))
        }
        Some(ver) => {
            let v = ver
                .as_u64()
                .ok_or_else(|| "overrides version must be an integer".to_string())?;
            if v == 1 {
                let v1: LegacyOverrideConfigV1 = serde_json::from_value(value)
                    .map_err(|e| format!("invalid legacy v1 overrides: {e}"))?;
                Ok(ParsedOverrides::V1(v1))
            } else if v == u64::from(OVERRIDES_VERSION_V2) {
                let v2: OverrideFileV2 = serde_json::from_value(value)
                    .map_err(|e| format!("invalid v2 overrides: {e}"))?;
                Ok(ParsedOverrides::V2(v2))
            } else if v > u64::from(OVERRIDES_VERSION_V2) {
                Ok(ParsedOverrides::UnsupportedVersion(
                    v.min(u64::from(u32::MAX)) as u32,
                ))
            } else {
                Err(format!("unsupported overrides version: {v}"))
            }
        }
    }
}

pub fn load_global_overrides_outcome(paths: &AppPaths) -> LoadOutcome<OverrideFileV2> {
    match load_global_overrides_disk_outcome(paths) {
        OverridesDiskOutcome::V2(v) => LoadOutcome::Ok(v),
        OverridesDiskOutcome::Missing => LoadOutcome::Missing,
        OverridesDiskOutcome::RecoveredV2 { value, err } => LoadOutcome::Recovered { value, err },
        OverridesDiskOutcome::Corrupt { err, quarantined } => {
            LoadOutcome::Corrupt { err, quarantined }
        }
        OverridesDiskOutcome::LegacyV1 { .. } => LoadOutcome::Corrupt {
            err: "legacy v1 overrides pending migration".to_string(),
            quarantined: None,
        },
        OverridesDiskOutcome::UnsupportedVersion(v) => LoadOutcome::Corrupt {
            err: format!("unsupported overrides version {v}"),
            quarantined: None,
        },
    }
}

pub fn save_global_overrides(paths: &AppPaths, overrides: &OverrideFileV2) -> Result<(), String> {
    let mut normalized = overrides.clone();
    normalized.version = OVERRIDES_VERSION_V2;
    JsonFile::standard(&paths.overrides_file).save(&normalized)
}

/// Write `overrides.v1.bak.json` atomically ONLY if it does not already exist,
/// preserving the first pre-migration snapshot forever.
pub fn write_v1_backup_if_absent(paths: &AppPaths, raw_json: &str) -> Result<(), String> {
    if paths.overrides_v1_backup_file.exists() {
        return Ok(());
    }
    crate::core::storage::atomic_write_text(&paths.overrides_v1_backup_file, raw_json, true)
}

pub fn load_migration_report(paths: &AppPaths) -> Option<Vec<Diagnostic>> {
    match JsonFile::standard(&paths.overrides_migration_report_file).load::<Vec<Diagnostic>>() {
        LoadOutcome::Ok(diags) | LoadOutcome::Recovered { value: diags, .. } => {
            (!diags.is_empty()).then_some(diags)
        }
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => None,
    }
}

pub fn save_migration_report(paths: &AppPaths, diags: &[Diagnostic]) -> Result<(), String> {
    if diags.is_empty() {
        delete_migration_report(paths);
        return Ok(());
    }
    JsonFile::standard(&paths.overrides_migration_report_file).save(diags)
}

pub fn delete_migration_report(paths: &AppPaths) {
    for p in [
        paths.overrides_migration_report_file.clone(),
        paths.root.join("overrides.migration-report.json.bak"),
    ] {
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn load_profiles(paths: &AppPaths) -> Vec<ProfileMeta> {
    let mut profiles = match JsonFile::secret(&paths.profiles_index).load::<Vec<ProfileMeta>>() {
        LoadOutcome::Ok(v) => v,
        LoadOutcome::Recovered { value, err } => {
            eprintln!("[vanta] profiles.json 已从备份恢复: {err}");
            value
        }
        LoadOutcome::Corrupt { err, quarantined } => {
            eprintln!(
                "[vanta] profiles.json 损坏（已隔离至 {:?}）: {err}",
                quarantined
            );
            Vec::new()
        }
        LoadOutcome::Missing => Vec::new(),
    };
    for profile in &mut profiles {
        profile.has_previous_version = paths.profile_yaml_backup(&profile.id).is_file();
    }
    profiles
}

pub fn save_profiles(paths: &AppPaths, profiles: &[ProfileMeta]) -> Result<(), String> {
    // Remote profile URLs and custom headers (often bearer tokens) live here, so
    // keep the index restricted to the current user like settings.json.
    JsonFile::secret(&paths.profiles_index).save(profiles)
}

pub fn read_profile_yaml(paths: &AppPaths, id: &str) -> Result<String, String> {
    validate_profile_id(id)?;
    fs::read_to_string(paths.profile_yaml(id))
        .map_err(|e| t!("core.profile.readProfileYamlFailed", e = e))
}

pub fn write_profile_yaml(paths: &AppPaths, id: &str, yaml: &str) -> Result<(), String> {
    validate_profile_id(id)?;
    atomic_write_text(&paths.profile_yaml(id), yaml, true)
}

pub fn has_profile_yaml_backup(paths: &AppPaths, id: &str) -> bool {
    validate_profile_id(id).is_ok() && paths.profile_yaml_backup(id).is_file()
}

pub fn read_profile_yaml_backup(paths: &AppPaths, id: &str) -> Result<String, String> {
    validate_profile_id(id)?;
    let bak = paths.profile_yaml_backup(id);
    if !bak.is_file() {
        return Err(t!("core.profile.noPreviousBackup"));
    }
    fs::read_to_string(bak).map_err(|e| t!("core.profile.readProfileYamlFailed", e = e))
}

pub fn write_profile_yaml_backup(paths: &AppPaths, id: &str, yaml: &str) -> Result<(), String> {
    validate_profile_id(id)?;
    atomic_write_text(&paths.profile_yaml_backup(id), yaml, true)
}

/// Tighten permissions on raw profile/backup files created by older versions
/// that wrote credential-bearing YAML with the process default (often 0644).
pub fn harden_existing_profile_permissions(_paths: &AppPaths) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut files = vec![_paths.overrides_v1_backup_file.clone()];
        if let Ok(entries) = fs::read_dir(&_paths.profiles_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.ends_with(".yaml") || name.ends_with(".yaml.bak") {
                    files.push(entry.path());
                }
            }
        }
        for path in files {
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.is_file() && metadata.permissions().mode() & 0o077 != 0 {
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProfileBackupMeta {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub expire_at: Option<i64>,
    pub updated_at: i64,
}

pub(crate) fn write_profile_backup_meta(
    paths: &AppPaths,
    id: &str,
    meta: &ProfileBackupMeta,
) -> Result<(), String> {
    validate_profile_id(id)?;
    let encoded = serde_json::to_string(meta)
        .map_err(|e| t!("core.profile.writeProfileYamlFailed", e = e))?;
    atomic_write_text(&paths.profile_yaml_backup_meta(id), &encoded, true)
}

pub(crate) fn write_profile_backup(
    paths: &AppPaths,
    id: &str,
    yaml: &str,
    meta: &ProfileMeta,
) -> Result<(), String> {
    validate_profile_id(id)?;
    let backup_yaml_path = paths.profile_yaml_backup(id);
    let backup_meta_path = paths.profile_yaml_backup_meta(id);
    let previous_yaml = fs::read_to_string(&backup_yaml_path).ok();
    let previous_meta = fs::read_to_string(&backup_meta_path).ok();
    write_profile_yaml_backup(paths, id, yaml)?;
    let backup_meta = ProfileBackupMeta {
        used_bytes: meta.used_bytes,
        total_bytes: meta.total_bytes,
        expire_at: meta.expire_at,
        updated_at: meta.updated_at,
    };
    if let Err(err) = write_profile_backup_meta(paths, id, &backup_meta) {
        let yaml_restore =
            restore_optional_profile_file(&backup_yaml_path, previous_yaml.as_deref());
        let meta_restore =
            restore_optional_profile_file(&backup_meta_path, previous_meta.as_deref());
        return match (yaml_restore, meta_restore) {
            (Ok(()), Ok(())) => Err(err),
            (yaml_res, meta_res) => Err(format!(
                "{err}; backup rollback failed: yaml={yaml_res:?}, meta={meta_res:?}"
            )),
        };
    }
    Ok(())
}

fn restore_optional_profile_file(path: &Path, previous: Option<&str>) -> Result<(), String> {
    match previous {
        Some(contents) => atomic_write_text(path, contents, false),
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        },
    }
}

fn with_rollback_error(error: String, rollback: Result<(), String>) -> String {
    match rollback {
        Ok(()) => error,
        Err(rollback_err) => format!("{error}; {rollback_err}"),
    }
}

fn insert_new_profile_and_save(
    paths: &AppPaths,
    mut profiles: Vec<ProfileMeta>,
    meta: &ProfileMeta,
) -> Result<(), String> {
    profiles.insert(0, meta.clone());
    save_profiles(paths, &profiles).map_err(|err| {
        with_rollback_error(
            err,
            restore_optional_profile_file(&paths.profile_yaml(&meta.id), None),
        )
    })
}

pub(crate) fn read_profile_backup_meta(paths: &AppPaths, id: &str) -> Option<ProfileBackupMeta> {
    validate_profile_id(id).ok()?;
    let raw = fs::read_to_string(paths.profile_yaml_backup_meta(id)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn remove_profile_yaml_backup(paths: &AppPaths, id: &str) {
    if validate_profile_id(id).is_err() {
        return;
    }
    let bak = paths.profile_yaml_backup(id);
    if bak.exists() {
        let _ = fs::remove_file(bak);
    }
    let meta = paths.profile_yaml_backup_meta(id);
    if meta.exists() {
        let _ = fs::remove_file(meta);
    }
}

/// Raw `rules:` entries of a stored profile YAML, before composition or policy overrides.
pub fn extract_raw_rules(raw_yaml: &str) -> Vec<String> {
    let Ok(doc) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(raw_yaml) else {
        return Vec::new();
    };
    doc.as_mapping()
        .and_then(|map| map.get(serde_yaml_ng::Value::from("rules")))
        .and_then(serde_yaml_ng::Value::as_sequence)
        .map(|seq| {
            seq.iter()
                .filter_map(serde_yaml_ng::Value::as_str)
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn extract_yaml_names_and_rule_count(raw_yaml: &str) -> (Vec<String>, Vec<String>, usize) {
    let Ok(doc) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(raw_yaml) else {
        return (Vec::new(), Vec::new(), 0);
    };
    let Some(map) = doc.as_mapping() else {
        return (Vec::new(), Vec::new(), 0);
    };
    let extract_names = |key: &str| -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        if let Some(seq) = map
            .get(serde_yaml_ng::Value::from(key))
            .and_then(|v| v.as_sequence())
        {
            for item in seq {
                if let Some(name) = item
                    .as_mapping()
                    .and_then(|m| m.get(serde_yaml_ng::Value::from("name")))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if seen.insert(name.to_string()) {
                        out.push(name.to_string());
                    }
                }
            }
        }
        out
    };
    let nodes = extract_names("proxies");
    let groups = extract_names("proxy-groups");
    let rules = map
        .get(serde_yaml_ng::Value::from("rules"))
        .and_then(|v| v.as_sequence())
        .map_or(0, Vec::len);
    (nodes, groups, rules)
}

/// Compute a lightweight structural diff between two raw profile YAML snapshots.
pub fn compute_profile_diff(
    profile_id: &str,
    profile_name: &str,
    old_yaml: &str,
    new_yaml: &str,
) -> crate::core::models::ProfileDiffSummary {
    let (old_nodes, old_groups, old_rules) = extract_yaml_names_and_rule_count(old_yaml);
    let (new_nodes, new_groups, new_rules) = extract_yaml_names_and_rule_count(new_yaml);
    let old_node_set: std::collections::HashSet<&str> =
        old_nodes.iter().map(String::as_str).collect();
    let new_node_set: std::collections::HashSet<&str> =
        new_nodes.iter().map(String::as_str).collect();
    let old_group_set: std::collections::HashSet<&str> =
        old_groups.iter().map(String::as_str).collect();
    let new_group_set: std::collections::HashSet<&str> =
        new_groups.iter().map(String::as_str).collect();

    let added_nodes: Vec<String> = new_nodes
        .iter()
        .filter(|n| !old_node_set.contains(n.as_str()))
        .cloned()
        .collect();
    let removed_nodes: Vec<String> = old_nodes
        .iter()
        .filter(|n| !new_node_set.contains(n.as_str()))
        .cloned()
        .collect();
    let added_groups: Vec<String> = new_groups
        .iter()
        .filter(|g| !old_group_set.contains(g.as_str()))
        .cloned()
        .collect();
    let removed_groups: Vec<String> = old_groups
        .iter()
        .filter(|g| !new_group_set.contains(g.as_str()))
        .cloned()
        .collect();

    let previous_node_count = old_nodes.len();
    let current_node_count = new_nodes.len();
    let node_drop_warning =
        previous_node_count > 0 && current_node_count.saturating_mul(2) < previous_node_count;

    crate::core::models::ProfileDiffSummary {
        profile_id: profile_id.to_string(),
        profile_name: profile_name.to_string(),
        added_nodes,
        removed_nodes,
        added_groups,
        removed_groups,
        previous_node_count,
        current_node_count,
        rule_count_delta: (new_rules as i64) - (old_rules as i64),
        node_drop_warning,
    }
}

pub fn commit_rolled_back_profile(
    paths: &AppPaths,
    id: &str,
    backup_yaml: &str,
) -> Result<ProfileMeta, String> {
    validate_profile_id(id)?;
    let mut profiles = load_profiles(paths);
    let idx = profiles
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;

    let (node_count, rule_count) = count_yaml_entities(backup_yaml);
    let current_yaml = read_profile_yaml(paths, id).ok();
    let backup_meta = read_profile_backup_meta(paths, id);
    write_profile_yaml(paths, id, backup_yaml)?;

    let target = &mut profiles[idx];
    target.updated_at = backup_meta
        .as_ref()
        .map(|meta| meta.updated_at)
        .unwrap_or_else(|| Utc::now().timestamp_millis());
    if let Some(meta) = &backup_meta {
        target.used_bytes = meta.used_bytes;
        target.total_bytes = meta.total_bytes;
        target.expire_at = meta.expire_at;
    }
    target.node_count = node_count;
    target.rule_count = rule_count;
    target.has_previous_version = false;

    let updated = target.clone();
    if let Err(err) = save_profiles(paths, &profiles) {
        let rollback =
            restore_optional_profile_file(&paths.profile_yaml(id), current_yaml.as_deref());
        return Err(with_rollback_error(err, rollback));
    }
    remove_profile_yaml_backup(paths, id);
    Ok(updated)
}

#[derive(Clone, Copy, Debug)]
struct RemoteUrlPolicy {
    allow_legacy_http: bool,
    allow_insecure_test_targets: bool,
}

const STRICT_REMOTE_URL_POLICY: RemoteUrlPolicy = RemoteUrlPolicy {
    allow_legacy_http: false,
    allow_insecure_test_targets: false,
};

const LEGACY_HTTP_REMOTE_URL_POLICY: RemoteUrlPolicy = RemoteUrlPolicy {
    allow_legacy_http: true,
    allow_insecure_test_targets: false,
};

#[cfg(test)]
const TEST_REMOTE_URL_POLICY: RemoteUrlPolicy = RemoteUrlPolicy {
    allow_legacy_http: true,
    allow_insecure_test_targets: true,
};

fn is_forbidden_domain(domain: &str) -> bool {
    let host = domain.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".lan")
        || host.ends_with(".home.arpa")
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0
        || a == 10
        || (a == 100 && (64..=127).contains(&b))
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (18..=19).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224
}

fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return true;
    }
    if let Some(mapped) = ip.to_ipv4_mapped().or_else(|| ip.to_ipv4()) {
        return is_non_public_ipv4(mapped);
    }
    if segments[0] == 0x0064 && segments[1] == 0xff9b {
        return true;
    }
    if segments[0] == 0x2001 && segments[1] == 0x0000 {
        return true;
    }
    if segments[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (segments[1] >> 8) as u8,
            segments[1] as u8,
            (segments[2] >> 8) as u8,
            segments[2] as u8,
        );
        return is_non_public_ipv4(embedded);
    }
    (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xffc0) == 0xfec0
        || (segments[0] == 0x2001 && segments[1] == 0x0db8)
        || (segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0)
}

pub(crate) fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_ipv4(v4),
        IpAddr::V6(v6) => is_non_public_ipv6(v6),
    }
}

fn validate_remote_url_with_policy(url: &str, policy: RemoteUrlPolicy) -> Result<(), String> {
    let parsed =
        reqwest::Url::parse(url).map_err(|e| t!("core.profile.invalidProfileUrlDetail", e = e))?;
    match parsed.scheme() {
        "https" => {}
        "http" if policy.allow_legacy_http || policy.allow_insecure_test_targets => {}
        "http" => return Err(t!("core.profile.profileUrlHttpsRequired")),
        other => return Err(t!("core.profile.unsupportedProfileScheme", other = other)),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(t!("core.profile.profileUrlCredentialsNotAllowed"));
    }
    let Some(host) = parsed.host() else {
        return Err(t!(
            "core.profile.invalidProfileUrlDetail",
            e = "missing host"
        ));
    };
    if !policy.allow_insecure_test_targets {
        let forbidden = match host {
            url::Host::Ipv4(ip) => is_non_public_ipv4(ip),
            url::Host::Ipv6(ip) => is_non_public_ipv6(ip),
            url::Host::Domain(domain) => is_forbidden_domain(domain),
        };
        if forbidden {
            return Err(t!("core.profile.profileUrlPrivateAddressForbidden"));
        }
    }
    Ok(())
}

pub(crate) fn validate_remote_url(url: &str) -> Result<(), String> {
    validate_remote_url_with_policy(url, STRICT_REMOTE_URL_POLICY)
}

pub(crate) fn validate_remote_url_legacy(url: &str) -> Result<(), String> {
    validate_remote_url_with_policy(url, LEGACY_HTTP_REMOTE_URL_POLICY)
}

pub fn validate_profile_headers(headers: &BTreeMap<String, String>) -> Result<(), String> {
    if headers.len() > 20 {
        return Err(t!("core.profile.customHeadersMax"));
    }
    let mut seen_lower = std::collections::HashSet::new();
    for (name, value) in headers {
        if name.trim().is_empty() || name.len() > 64 {
            return Err(t!("core.profile.invalidHeaderName", name = name));
        }
        HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| t!("core.profile.invalidHeaderName", name = name))?;
        if !seen_lower.insert(name.trim().to_ascii_lowercase()) {
            return Err(t!("core.profile.duplicateHeaderName", name = name));
        }
        if value.len() > 1024 || value.contains('\r') || value.contains('\n') {
            return Err(t!("core.profile.invalidHeaderValue", name = name));
        }
        HeaderValue::from_str(value)
            .map_err(|_| t!("core.profile.invalidHeaderValue", name = name))?;
    }
    Ok(())
}

pub(crate) const MAX_PROFILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_PROFILE_REDIRECTS: usize = 5;
const FETCH_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const FETCH_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const AUTO_PROXY_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const AUTO_PROXY_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

#[derive(Debug, Clone)]
pub struct FakeIpDnsContext {
    pub controller_base: String,
    pub controller_secret: String,
    pub fake_ip_range: String,
    pub fake_ip_range6: String,
    pub ipv6: bool,
}

impl FakeIpDnsContext {
    fn is_configured_fake_ip(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(_) => crate::core::runtime_dns::ip_in_cidr(ip, &self.fake_ip_range),
            IpAddr::V6(_) => crate::core::runtime_dns::ip_in_cidr(ip, &self.fake_ip_range6),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RemoteFetchContext {
    pub mode: ProfileFetchMode,
    pub core_running: bool,
    pub mixed_port: u16,
    pub fake_ip_dns: Option<FakeIpDnsContext>,
}

enum FetchError {
    Transport(reqwest::Error),
    GatewayStatus(reqwest::StatusCode),
    Fatal(String),
}

impl FetchError {
    fn should_fallback_to_direct(&self) -> bool {
        match self {
            // Retry once directly when the proxy transport cannot connect, times out,
            // or returns 502/503/504 (typical when the active node is dead).
            Self::Transport(err) => err.is_connect() || err.is_timeout(),
            Self::GatewayStatus(_) => true,
            Self::Fatal(_) => false,
        }
    }

    fn into_message(self) -> String {
        match self {
            Self::Transport(req_err) => {
                t!(
                    "core.profile.fetchProfileFailed",
                    e = format_reqwest_error(req_err)
                )
            }
            Self::GatewayStatus(status) => t!("core.profile.profileHttpStatus", arg0 = status),
            Self::Fatal(msg) => msg,
        }
    }
}

fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut message = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !text.is_empty() && !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}

pub(crate) fn format_reqwest_error(err: reqwest::Error) -> String {
    let err = err.without_url();
    format_error_chain(&err)
}

#[derive(Debug, serde::Deserialize)]
struct ControllerDnsResponse {
    #[serde(rename = "Answer", default)]
    answer: Option<Vec<ControllerDnsAnswer>>,
}

#[derive(Debug, serde::Deserialize)]
struct ControllerDnsAnswer {
    #[serde(rename = "type", default)]
    record_type: u32,
    #[serde(default)]
    data: String,
}

fn blocked_destination_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "blocked non-public profile destination",
    )
}

async fn resolve_real_public_ips_via_controller(
    host: &str,
    dns_ctx: &FakeIpDnsContext,
) -> Result<Vec<std::net::SocketAddr>, std::io::Error> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(3))
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| std::io::Error::other(format_reqwest_error(e)))?;

    let base = dns_ctx.controller_base.trim_end_matches('/');
    let mut verified = Vec::new();
    let record_types: &[&str] = if dns_ctx.ipv6 { &["A", "AAAA"] } else { &["A"] };

    for record_type in record_types {
        let mut url = reqwest::Url::parse(&format!("{base}/dns/query"))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("name", host)
            .append_pair("type", record_type);
        let mut req = client.get(url);
        if !dns_ctx.controller_secret.is_empty() {
            req = req.header(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", dns_ctx.controller_secret),
            );
        }
        let resp = req
            .send()
            .await
            .map_err(|e| std::io::Error::other(format_reqwest_error(e)))?;
        if !resp.status().is_success() {
            continue;
        }
        let parsed: ControllerDnsResponse = resp
            .json()
            .await
            .map_err(|e| std::io::Error::other(format_reqwest_error(e)))?;
        for ans in parsed.answer.unwrap_or_default() {
            if !matches!(ans.record_type, 1 | 28) {
                continue;
            }
            let Ok(ip) = ans.data.trim().parse::<IpAddr>() else {
                continue;
            };
            if is_non_public_ip(ip) {
                return Err(blocked_destination_error());
            }
            let addr = std::net::SocketAddr::new(ip, 0);
            if !verified.contains(&addr) {
                verified.push(addr);
            }
        }
    }

    if verified.is_empty() {
        return Err(blocked_destination_error());
    }
    Ok(verified)
}

async fn resolve_filtered_addrs(
    host: &str,
    os_addrs: Vec<std::net::SocketAddr>,
    fake_ip_dns: Option<&FakeIpDnsContext>,
) -> Result<Vec<std::net::SocketAddr>, std::io::Error> {
    if !os_addrs.iter().any(|addr| is_non_public_ip(addr.ip())) {
        return Ok(os_addrs);
    }
    let Some(dns_ctx) = fake_ip_dns else {
        return Err(blocked_destination_error());
    };
    let all_non_public_are_fake = os_addrs
        .iter()
        .filter(|addr| is_non_public_ip(addr.ip()))
        .all(|addr| dns_ctx.is_configured_fake_ip(addr.ip()));
    if !all_non_public_are_fake {
        return Err(blocked_destination_error());
    }
    resolve_real_public_ips_via_controller(host, dns_ctx).await
}

struct PublicOnlyResolver {
    fake_ip_dns: Option<FakeIpDnsContext>,
}

impl reqwest::dns::Resolve for PublicOnlyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        let fake_ip_dns = self.fake_ip_dns.clone();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let filtered = resolve_filtered_addrs(&host, addrs, fake_ip_dns.as_ref())
                .await
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?;
            Ok(Box::new(filtered.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn profile_proxy_url(port: u16, policy: RemoteUrlPolicy) -> String {
    if policy.allow_insecure_test_targets {
        format!("http://127.0.0.1:{port}")
    } else {
        format!("socks5://127.0.0.1:{port}")
    }
}

fn build_fetch_client(
    proxy_port: Option<u16>,
    connect_timeout: std::time::Duration,
    total_timeout: std::time::Duration,
    policy: RemoteUrlPolicy,
    fake_ip_dns: Option<FakeIpDnsContext>,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(total_timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("clash-verge/v2.0.0 mihomo/1.19");
    if let Some(port) = proxy_port {
        let proxy_url = profile_proxy_url(port, policy);
        let proxy = reqwest::Proxy::all(&proxy_url).map_err(|e| {
            t!(
                "core.profile.createHttpClientFailed",
                e = format_reqwest_error(e)
            )
        })?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }
    if !policy.allow_insecure_test_targets {
        builder = builder.dns_resolver(Arc::new(PublicOnlyResolver { fake_ip_dns }));
    }
    builder.build().map_err(|e| {
        t!(
            "core.profile.createHttpClientFailed",
            e = format_reqwest_error(e)
        )
    })
}

fn is_same_origin(a: &reqwest::Url, b: &reqwest::Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str().map(|h| h.to_ascii_lowercase())
            == b.host_str().map(|h| h.to_ascii_lowercase())
        && a.port_or_known_default() == b.port_or_known_default()
}

async fn fetch_remote_with_client(
    client: &reqwest::Client,
    url: &str,
    headers: &BTreeMap<String, String>,
    policy: RemoteUrlPolicy,
) -> Result<(String, ProfileUserInfo), FetchError> {
    let mut current_url = reqwest::Url::parse(url)
        .map_err(|e| FetchError::Fatal(t!("core.profile.invalidProfileUrl", e = e)))?;
    let mut send_custom_headers = true;
    let mut response = None;

    for hop in 0..=MAX_PROFILE_REDIRECTS {
        validate_remote_url_with_policy(current_url.as_str(), policy).map_err(FetchError::Fatal)?;
        let mut request = client.get(current_url.clone());
        if send_custom_headers {
            for (name, value) in headers {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let resp = match request.send().await {
            Ok(resp) => resp,
            Err(err) => return Err(FetchError::Transport(err)),
        };

        if resp.status().is_redirection() {
            if hop == MAX_PROFILE_REDIRECTS {
                return Err(FetchError::Fatal(t!("core.profile.tooManyRedirects")));
            }
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| FetchError::Fatal(t!("core.profile.redirectMissingLocation")))?;
            let next_url = current_url
                .join(location)
                .map_err(|e| FetchError::Fatal(t!("core.profile.invalidRedirectUrl", e = e)))?;
            validate_remote_url_with_policy(next_url.as_str(), policy)
                .map_err(FetchError::Fatal)?;
            if !is_same_origin(&current_url, &next_url) {
                send_custom_headers = false;
            }
            current_url = next_url;
            continue;
        }
        response = Some(resp);
        break;
    }

    let response =
        response.ok_or_else(|| FetchError::Fatal(t!("core.profile.tooManyRedirects")))?;

    if !response.status().is_success() {
        let status = response.status();
        if matches!(status.as_u16(), 502..=504) {
            return Err(FetchError::GatewayStatus(status));
        }
        return Err(FetchError::Fatal(t!(
            "core.profile.profileHttpStatus",
            arg0 = status
        )));
    }

    let userinfo = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .map(parse_profile_userinfo)
        .unwrap_or_default();

    let raw_bytes = crate::core::read_response_bytes_limited(
        response,
        MAX_PROFILE_BYTES,
        || {
            t!(
                "core.profile.profileTooLarge",
                max = MAX_PROFILE_BYTES / (1024 * 1024)
            )
        },
        |e| {
            t!(
                "core.profile.readProfileContentFailed",
                e = format_reqwest_error(e)
            )
        },
    )
    .await
    .map_err(FetchError::Fatal)?;
    let body = String::from_utf8(raw_bytes)
        .map_err(|e| FetchError::Fatal(t!("core.profile.readProfileContentFailed", e = e)))?;

    // Basic YAML sanity check before saving
    serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&body)
        .map_err(|e| FetchError::Fatal(t!("core.profile.fetchedNotVantaYaml", e = e)))?;

    Ok((body, userinfo))
}

async fn fetch_remote_profile_with_policy(
    url: &str,
    headers: &BTreeMap<String, String>,
    ctx: RemoteFetchContext,
    policy: RemoteUrlPolicy,
) -> Result<(String, ProfileUserInfo), String> {
    validate_remote_url_with_policy(url, policy)?;
    validate_profile_headers(headers)?;

    let proxy_available = ctx.core_running && ctx.mixed_port > 0;
    match ctx.mode {
        ProfileFetchMode::Direct => {
            let client = build_fetch_client(
                None,
                FETCH_CONNECT_TIMEOUT,
                FETCH_TOTAL_TIMEOUT,
                policy,
                ctx.fake_ip_dns,
            )?;
            fetch_remote_with_client(&client, url, headers, policy)
                .await
                .map_err(FetchError::into_message)
        }
        ProfileFetchMode::Proxy => {
            if !proxy_available {
                return Err(t!("core.profile.proxyFetchCoreNotRunning"));
            }
            let client = build_fetch_client(
                Some(ctx.mixed_port),
                FETCH_CONNECT_TIMEOUT,
                FETCH_TOTAL_TIMEOUT,
                policy,
                ctx.fake_ip_dns,
            )?;
            fetch_remote_with_client(&client, url, headers, policy)
                .await
                .map_err(FetchError::into_message)
        }
        ProfileFetchMode::Auto => {
            if proxy_available {
                let proxy_client = build_fetch_client(
                    Some(ctx.mixed_port),
                    AUTO_PROXY_CONNECT_TIMEOUT,
                    AUTO_PROXY_TOTAL_TIMEOUT,
                    policy,
                    ctx.fake_ip_dns.clone(),
                )?;
                match fetch_remote_with_client(&proxy_client, url, headers, policy).await {
                    Ok(ok) => return Ok(ok),
                    Err(err) if err.should_fallback_to_direct() => {}
                    Err(err) => return Err(err.into_message()),
                }
            }
            let direct_client = build_fetch_client(
                None,
                FETCH_CONNECT_TIMEOUT,
                FETCH_TOTAL_TIMEOUT,
                policy,
                ctx.fake_ip_dns,
            )?;
            fetch_remote_with_client(&direct_client, url, headers, policy)
                .await
                .map_err(FetchError::into_message)
        }
    }
}

pub async fn fetch_remote_profile(
    url: &str,
    headers: &BTreeMap<String, String>,
    ctx: RemoteFetchContext,
) -> Result<(String, ProfileUserInfo), String> {
    fetch_remote_profile_with_policy(url, headers, ctx, STRICT_REMOTE_URL_POLICY).await
}

pub(crate) async fn fetch_remote_profile_legacy(
    url: &str,
    headers: &BTreeMap<String, String>,
    ctx: RemoteFetchContext,
) -> Result<(String, ProfileUserInfo), String> {
    fetch_remote_profile_with_policy(url, headers, ctx, LEGACY_HTTP_REMOTE_URL_POLICY).await
}

fn default_profile_display_name(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| t!("core.profile.remoteProfile"))
}

pub fn save_fetched_remote_profile(
    paths: &AppPaths,
    url: String,
    name: Option<String>,
    headers: BTreeMap<String, String>,
    fetch_mode: ProfileFetchMode,
    body: String,
    userinfo: ProfileUserInfo,
) -> Result<ProfileMeta, String> {
    let trimmed_url = url.trim().to_string();
    let (node_count, rule_count) = count_yaml_entities(&body);

    let id = format!("prof-{}", Uuid::new_v4().simple());
    write_profile_yaml(paths, &id, &body)?;

    let display_name = name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_profile_display_name(&trimmed_url));

    let meta = ProfileMeta {
        id,
        name: display_name,
        url: Some(trimmed_url),
        headers,
        fetch_mode,
        profile_type: "remote".to_string(),
        updated_at: Utc::now().timestamp_millis(),
        used_bytes: userinfo.upload.saturating_add(userinfo.download),
        total_bytes: userinfo.total,
        expire_at: userinfo.expire_sec.map(|s| s * 1000),
        node_count,
        rule_count,
        has_previous_version: false,
    };

    insert_new_profile_and_save(paths, load_profiles(paths), &meta)?;
    Ok(meta)
}

pub fn commit_refreshed_remote_profile(
    paths: &AppPaths,
    id: &str,
    body: String,
    userinfo: ProfileUserInfo,
) -> Result<ProfileMeta, String> {
    validate_profile_id(id)?;
    let mut profiles = load_profiles(paths);
    let idx = profiles
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;

    let (node_count, rule_count) = count_yaml_entities(&body);
    let previous_yaml = fs::read_to_string(paths.profile_yaml(id)).ok();
    write_profile_yaml(paths, id, &body)?;

    let target = &mut profiles[idx];
    target.updated_at = Utc::now().timestamp_millis();
    target.used_bytes = userinfo.upload.saturating_add(userinfo.download);
    target.total_bytes = userinfo.total;
    target.expire_at = userinfo.expire_sec.map(|s| s * 1000);
    target.node_count = node_count;
    target.rule_count = rule_count;

    let updated = target.clone();
    if let Err(err) = save_profiles(paths, &profiles) {
        let rollback =
            restore_optional_profile_file(&paths.profile_yaml(id), previous_yaml.as_deref());
        return Err(with_rollback_error(err, rollback));
    }
    Ok(updated)
}

pub fn import_local_profile(
    paths: &AppPaths,
    name: String,
    yaml: String,
) -> Result<ProfileMeta, String> {
    serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&yaml)
        .map_err(|e| t!("core.profile.invalidYaml", e = e))?;
    let (node_count, rule_count) = count_yaml_entities(&yaml);
    let id = format!("prof-{}", Uuid::new_v4().simple());
    write_profile_yaml(paths, &id, &yaml)?;

    let meta = ProfileMeta {
        id,
        name: if name.trim().is_empty() {
            t!("core.profile.localProfile")
        } else {
            name.trim().to_string()
        },
        url: None,
        headers: BTreeMap::new(),
        fetch_mode: ProfileFetchMode::default(),
        profile_type: "local".to_string(),
        updated_at: Utc::now().timestamp_millis(),
        used_bytes: 0,
        total_bytes: 0,
        expire_at: None,
        node_count,
        rule_count,
        has_previous_version: false,
    };

    insert_new_profile_and_save(paths, load_profiles(paths), &meta)?;
    Ok(meta)
}

/// Whether two profile snapshots would fetch the same bytes with the same
/// request policy. Used to detect metadata edits racing an in-flight refresh.
pub fn same_fetch_source(a: &ProfileMeta, b: &ProfileMeta) -> bool {
    a.url == b.url && a.headers == b.headers && a.fetch_mode == b.fetch_mode
}

pub fn delete_profile(paths: &AppPaths, id: &str) -> Result<(), String> {
    validate_profile_id(id)?;
    let mut profiles = load_profiles(paths);
    profiles.retain(|p| p.id != id);
    save_profiles(paths, &profiles)?;
    let yaml_path = paths.profile_yaml(id);
    if yaml_path.exists() {
        let _ = fs::remove_file(yaml_path);
    }
    remove_profile_yaml_backup(paths, id);
    let overrides_path = paths.profile_overrides(id);
    if overrides_path.exists() {
        let _ = fs::remove_file(&overrides_path);
    }
    let overrides_bak = paths.profiles_dir.join(format!("{id}.overrides.json.bak"));
    if overrides_bak.exists() {
        let _ = fs::remove_file(overrides_bak);
    }
    Ok(())
}

pub struct ProfileDeletionSnapshot {
    files: Vec<(PathBuf, Option<String>)>,
}

pub fn capture_profile_deletion_snapshot(
    paths: &AppPaths,
    id: &str,
) -> Result<ProfileDeletionSnapshot, String> {
    validate_profile_id(id)?;
    let targets = [
        paths.profile_yaml(id),
        paths.profile_yaml_backup(id),
        paths.profile_yaml_backup_meta(id),
        paths.profile_overrides(id),
        paths.profiles_dir.join(format!("{id}.overrides.json.bak")),
        paths.profiles_index.clone(),
    ];
    let files = targets
        .into_iter()
        .map(|path| {
            let content = match fs::read_to_string(&path) {
                Ok(text) => Some(text),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => return Err(format!("read {} failed: {err}", path.display())),
            };
            Ok((path, content))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(ProfileDeletionSnapshot { files })
}

pub fn restore_deleted_profile(snapshot: &ProfileDeletionSnapshot) -> Result<(), String> {
    let mut first_error: Option<String> = None;
    for (path, previous) in &snapshot.files {
        if let Err(err) = restore_optional_profile_file(path, previous.as_deref()) {
            if first_error.is_none() {
                first_error = Some(err);
            }
        }
    }
    match first_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

pub fn clone_profile_to_local(
    paths: &AppPaths,
    id: &str,
    new_name: Option<String>,
) -> Result<ProfileMeta, String> {
    validate_profile_id(id)?;
    let profiles = load_profiles(paths);
    let source = profiles
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| t!("core.profile.sourceProfileNotFound"))?;
    let yaml = read_profile_yaml(paths, id)?;
    let name = new_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| t!("core.profile.localCopyName", arg0 = source.name));
    import_local_profile(paths, name, yaml)
}

/// Restore a previously captured `ProfileMeta` entry (used to roll back a
/// remote refresh whose downloaded YAML was rejected by validation).
pub fn restore_profile_meta(paths: &AppPaths, meta: &ProfileMeta) -> Result<(), String> {
    validate_profile_id(&meta.id)?;
    let mut profiles = load_profiles(paths);
    let Some(slot) = profiles.iter_mut().find(|profile| profile.id == meta.id) else {
        return Ok(());
    };
    *slot = meta.clone();
    save_profiles(paths, &profiles)
}

pub fn update_profile_meta(
    paths: &AppPaths,
    id: &str,
    name: String,
    url: Option<String>,
    headers: Option<BTreeMap<String, String>>,
    fetch_mode: Option<ProfileFetchMode>,
) -> Result<ProfileMeta, String> {
    validate_profile_id(id)?;
    let trimmed_name = name.trim().to_string();
    if trimmed_name.is_empty() {
        return Err(t!("core.profile.profileNameEmpty"));
    }
    let mut profiles = load_profiles(paths);
    let idx = profiles
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| t!("core.profile.configNotFound"))?;

    profiles[idx].name = trimmed_name;
    if profiles[idx].profile_type == "remote" {
        if let Some(u) = url {
            let trimmed_url = u.trim().to_string();
            if trimmed_url.is_empty() {
                return Err(t!("core.profile.remoteProfileUrlEmpty"));
            }
            if profiles[idx].url.as_deref() == Some(trimmed_url.as_str()) {
                validate_remote_url_legacy(&trimmed_url)?;
            } else {
                validate_remote_url(&trimmed_url)?;
            }
            profiles[idx].url = Some(trimmed_url);
        }
        if let Some(headers) = headers {
            validate_profile_headers(&headers)?;
            profiles[idx].headers = headers;
        }
        if let Some(mode) = fetch_mode {
            profiles[idx].fetch_mode = mode;
        }
    }

    let updated = profiles[idx].clone();
    save_profiles(paths, &profiles)?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_raw_rules_reads_only_the_rules_sequence() {
        let yaml = "rules:\n  - DOMAIN-SUFFIX,openai.com,Proxy\n  - \"MATCH,Proxy\"\n";
        assert_eq!(
            extract_raw_rules(yaml),
            vec!["DOMAIN-SUFFIX,openai.com,Proxy", "MATCH,Proxy"]
        );
        assert!(extract_raw_rules("proxies: []\n").is_empty());
        assert!(extract_raw_rules("not: [valid").is_empty());
    }

    #[test]
    fn parses_full_userinfo_header() {
        let h = "upload=1048576; download=2097152; total=107374182400; expire=1790000000";
        let info = parse_profile_userinfo(h);
        assert_eq!(info.upload, 1_048_576);
        assert_eq!(info.download, 2_097_152);
        assert_eq!(info.total, 107_374_182_400);
        assert_eq!(info.expire_sec, Some(1_790_000_000));
    }

    #[test]
    fn tolerates_partial_or_malformed_userinfo() {
        let h = "download=512; expire=invalid; foo=bar";
        let info = parse_profile_userinfo(h);
        assert_eq!(info.upload, 0);
        assert_eq!(info.download, 512);
        assert_eq!(info.total, 0);
        assert_eq!(info.expire_sec, None);
    }

    #[test]
    fn rejects_path_traversal_profile_ids() {
        let root = std::env::temp_dir().join(format!(
            "vanta-profile-store-traversal-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();

        for bad in ["../escape", "a/b", "a\\b", "", "a..b", "prof x"] {
            assert!(read_profile_yaml(&paths, bad).is_err(), "read {bad}");
            assert!(
                write_profile_yaml(&paths, bad, "rules: []").is_err(),
                "write {bad}"
            );
            assert!(delete_profile(&paths, bad).is_err(), "delete {bad}");
        }
        assert!(!paths.root.join("escape.yaml").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn restore_profile_meta_reverts_refreshed_metadata() {
        let root = std::env::temp_dir().join(format!(
            "vanta-profile-store-restore-meta-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let original =
            import_local_profile(&paths, "源配置".into(), "rules:\n  - MATCH,DIRECT\n".into())
                .unwrap();
        let mut refreshed = original.clone();
        refreshed.updated_at += 60_000;
        refreshed.node_count = 99;
        let mut profiles = load_profiles(&paths);
        profiles[0] = refreshed;
        save_profiles(&paths, &profiles).unwrap();

        restore_profile_meta(&paths, &original).unwrap();
        let restored = load_profiles(&paths);
        assert_eq!(restored[0].updated_at, original.updated_at);
        assert_eq!(restored[0].node_count, original.node_count);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn validates_custom_profile_headers() {
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_string(), "Bearer token".to_string());
        headers.insert("X-Custom".to_string(), "value".to_string());
        assert!(validate_profile_headers(&headers).is_ok());

        let mut bad_name = BTreeMap::new();
        bad_name.insert("Bad Header".to_string(), "v".to_string());
        assert!(validate_profile_headers(&bad_name).is_err());

        let mut bad_value = BTreeMap::new();
        bad_value.insert("X-Test".to_string(), "line1\r\nline2".to_string());
        assert!(validate_profile_headers(&bad_value).is_err());

        let mut dup_case = BTreeMap::new();
        dup_case.insert("User-Agent".to_string(), "One".to_string());
        dup_case.insert("user-agent".to_string(), "Two".to_string());
        assert!(validate_profile_headers(&dup_case).is_err());

        assert_eq!(
            default_profile_display_name("https://user:pass@sub.example.com:8443/sub?token=secret"),
            "sub.example.com"
        );
    }

    #[test]
    fn blocks_ipv6_transition_prefixes_and_allows_public_ipv6() {
        for raw in [
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "2001::1",
            "2002:7f00:1::",
            "2002:0a00:1::",
            "::ffff:127.0.0.1",
            "fc00::1",
            "fe80::1",
        ] {
            assert!(
                is_non_public_ipv6(raw.parse().unwrap()),
                "{raw} should be blocked"
            );
        }
        assert!(!is_non_public_ipv6("2606:4700:4700::1111".parse().unwrap()));
        assert!(!is_non_public_ipv6("2002:0808:0808::".parse().unwrap()));
    }

    #[tokio::test]
    async fn public_only_resolver_rejects_loopback_answers() {
        use reqwest::dns::{Name, Resolve};
        let name: Name = "localhost".parse().unwrap();
        let result = PublicOnlyResolver { fake_ip_dns: None }.resolve(name).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn resolve_filtered_addrs_blocks_fake_ip_when_inactive_and_pins_real_public_ips_when_active(
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let fake_v4: std::net::SocketAddr = "198.18.0.161:0".parse().unwrap();
        let fake_v6: std::net::SocketAddr = "[fc00::42]:0".parse().unwrap();
        assert!(
            resolve_filtered_addrs("sub.example.com", vec![fake_v4], None)
                .await
                .is_err()
        );
        assert!(
            resolve_filtered_addrs("sub.example.com", vec![fake_v6], None)
                .await
                .is_err()
        );

        async fn spawn_mock_dns(
            a_body: &'static str,
            aaaa_body: &'static str,
        ) -> (String, tokio::task::JoinHandle<()>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let handle = tokio::spawn(async move {
                for _ in 0..2 {
                    let Ok((mut socket, _)) = listener.accept().await else {
                        break;
                    };
                    let mut buf = [0u8; 2048];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let body = if req.contains("type=AAAA") {
                        aaaa_body
                    } else {
                        a_body
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                }
            });
            (format!("http://{addr}"), handle)
        }

        let (base, server) = spawn_mock_dns(
            r#"{"Status":0,"Answer":[{"name":"sub.example.com","type":1,"TTL":60,"data":"93.184.216.34"}]}"#,
            r#"{"Status":0,"Answer":[{"name":"sub.example.com","type":28,"TTL":60,"data":"2606:2800:220:1:248:1893:25c8:1946"}]}"#,
        )
        .await;
        let dns_ctx = FakeIpDnsContext {
            controller_base: base,
            controller_secret: "secret".to_string(),
            fake_ip_range: "198.18.0.1/16".to_string(),
            fake_ip_range6: "fc00::/18".to_string(),
            ipv6: true,
        };
        let pinned =
            resolve_filtered_addrs("sub.example.com", vec![fake_v4, fake_v6], Some(&dns_ctx))
                .await
                .expect("mixed IPv4+IPv6 fake-ip should resolve to pinned real public IPs");
        server.await.unwrap();
        assert_eq!(
            pinned,
            vec![
                "93.184.216.34:0".parse().unwrap(),
                "[2606:2800:220:1:248:1893:25c8:1946]:0".parse().unwrap(),
            ]
        );

        let non_fake_ula: std::net::SocketAddr = "[fd00::1]:0".parse().unwrap();
        assert!(resolve_filtered_addrs(
            "sub.example.com",
            vec![fake_v4, non_fake_ula],
            Some(&dns_ctx)
        )
        .await
        .is_err());

        let (ssrf_base, ssrf_server) = spawn_mock_dns(
            r#"{"Status":0,"Answer":[{"name":"ssrf.example","type":1,"TTL":60,"data":"127.0.0.1"}]}"#,
            r#"{"Status":0,"Answer":[]}"#,
        )
        .await;
        let ssrf_ctx = FakeIpDnsContext {
            controller_base: ssrf_base,
            controller_secret: String::new(),
            fake_ip_range: "100.64.0.1/16".to_string(),
            fake_ip_range6: "fd12:3456::/64".to_string(),
            ipv6: false,
        };
        let custom_fake: std::net::SocketAddr = "100.64.0.9:0".parse().unwrap();
        let err = resolve_filtered_addrs("ssrf.example", vec![custom_fake], Some(&ssrf_ctx))
            .await
            .unwrap_err();
        ssrf_server.abort();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn format_reqwest_error_preserves_nested_cause_and_redacts_url_token() {
        let client = build_fetch_client(
            None,
            std::time::Duration::from_secs(2),
            std::time::Duration::from_secs(2),
            STRICT_REMOTE_URL_POLICY,
            None,
        )
        .unwrap();
        let err = client
            .get("https://localhost/sub?token=super-secret-token")
            .send()
            .await
            .unwrap_err();
        let formatted = format_reqwest_error(err);
        assert!(
            formatted.contains("blocked non-public profile destination"),
            "missing nested resolver cause: {formatted}"
        );
        assert!(
            !formatted.contains("super-secret-token"),
            "leaked URL token: {formatted}"
        );
    }

    #[test]
    fn error_chain_formatting_includes_nested_sources() {
        #[derive(Debug)]
        struct TestError(&'static str, Option<Box<TestError>>);

        impl std::fmt::Display for TestError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.0)
            }
        }

        impl std::error::Error for TestError {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.1
                    .as_deref()
                    .map(|err| err as &(dyn std::error::Error + 'static))
            }
        }

        let err = TestError(
            "error sending request",
            Some(Box::new(TestError(
                "client error (Connect)",
                Some(Box::new(TestError("connection refused", None))),
            ))),
        );
        assert_eq!(
            format_error_chain(&err),
            "error sending request: client error (Connect): connection refused"
        );
    }

    #[test]
    fn proxy_fetch_uses_socks5_for_local_dns_pinning() {
        assert!(profile_proxy_url(7897, STRICT_REMOTE_URL_POLICY).starts_with("socks5://"));
        assert!(profile_proxy_url(7897, TEST_REMOTE_URL_POLICY).starts_with("http://"));
    }

    #[test]
    fn update_profile_meta_allows_legacy_http_only_when_url_is_unchanged() {
        let root =
            std::env::temp_dir().join(format!("vanta-profile-legacy-{}", Uuid::new_v4().simple()));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_string(), "Bearer keep".to_string());
        let meta = ProfileMeta {
            id: "prof-legacy".to_string(),
            name: "Legacy".to_string(),
            url: Some("http://example.com/sub?token=abc".to_string()),
            headers: headers.clone(),
            fetch_mode: ProfileFetchMode::Auto,
            profile_type: "remote".to_string(),
            updated_at: 0,
            used_bytes: 0,
            total_bytes: 0,
            expire_at: None,
            node_count: 0,
            rule_count: 0,
            has_previous_version: false,
        };
        save_profiles(&paths, &[meta]).unwrap();

        let updated = update_profile_meta(
            &paths,
            "prof-legacy",
            "Renamed".to_string(),
            Some("http://example.com/sub?token=abc".to_string()),
            None,
            None,
        )
        .unwrap();
        assert_eq!(updated.name, "Renamed");
        assert_eq!(
            updated.url.as_deref(),
            Some("http://example.com/sub?token=abc")
        );

        let err = update_profile_meta(
            &paths,
            "prof-legacy",
            "Renamed".to_string(),
            Some("http://example.com/other".to_string()),
            None,
            None,
        )
        .unwrap_err();
        assert!(!err.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_http_policy_allows_existing_http_urls_but_still_blocks_private() {
        assert!(validate_remote_url_legacy("http://example.com/sub").is_ok());
        assert!(validate_remote_url("http://example.com/sub").is_err());
        assert!(validate_remote_url_legacy("http://127.0.0.1/sub").is_err());
        assert!(validate_remote_url_legacy("http://10.0.0.1/sub").is_err());
    }

    #[test]
    fn rejects_non_http_profile_urls() {
        assert!(validate_remote_url("https://example.com/sub").is_ok());
        assert!(validate_remote_url("http://127.0.0.1:8080/sub").is_err());
        assert!(validate_remote_url("https://127.0.0.1:8443/sub").is_err());
        assert!(validate_remote_url("https://10.0.0.1/sub").is_err());
        assert!(validate_remote_url("https://169.254.169.254/latest").is_err());
        assert!(validate_remote_url("https://[::1]/sub").is_err());
        assert!(validate_remote_url("https://localhost/sub").is_err());
        assert!(validate_remote_url("https://user:pass@example.com/sub").is_err());
        assert!(validate_remote_url("http://example.com/sub").is_err());
        assert!(validate_remote_url("file:///etc/passwd").is_err());
        assert!(validate_remote_url("not a url").is_err());
    }

    #[test]
    fn clone_copies_profile_and_delete_cleans_up() {
        let root = std::env::temp_dir().join(format!(
            "vanta-profile-store-lifecycle-{}",
            Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();

        let src =
            import_local_profile(&paths, "源配置".into(), "rules:\n  - MATCH,DIRECT\n".into())
                .unwrap();
        let cloned = clone_profile_to_local(&paths, &src.id, Some("副本".into())).unwrap();
        assert_eq!(
            read_profile_yaml(&paths, &cloned.id).unwrap(),
            read_profile_yaml(&paths, &src.id).unwrap()
        );

        delete_profile(&paths, &src.id).unwrap();
        assert!(!paths.profile_yaml(&src.id).exists());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn profile_meta_defaults_missing_fetch_mode_to_auto() {
        let json = r#"{
            "id": "p1",
            "name": "Legacy",
            "url": "https://example.com/sub",
            "type": "remote",
            "updatedAt": 0,
            "usedBytes": 0,
            "totalBytes": 0,
            "expireAt": null,
            "nodeCount": 0,
            "ruleCount": 0
        }"#;
        let parsed: ProfileMeta = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.fetch_mode, ProfileFetchMode::Auto);
    }

    #[tokio::test]
    async fn proxy_fetch_mode_fails_explicitly_when_core_stopped() {
        let err = fetch_remote_profile(
            "https://example.com/sub?token=secret-tok",
            &BTreeMap::new(),
            RemoteFetchContext {
                mode: ProfileFetchMode::Proxy,
                core_running: false,
                mixed_port: 0,
                fake_ip_dns: None,
            },
        )
        .await
        .unwrap_err();
        assert!(!err.contains("secret-tok"));
    }

    #[tokio::test]
    async fn auto_fetch_falls_back_to_direct_on_proxy_connect_error_and_redacts_url() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let body = "rules:\n  - MATCH,DIRECT\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        });

        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);

        let (body, _) = fetch_remote_profile_with_policy(
            &format!("http://{addr}/sub?token=secret123"),
            &BTreeMap::new(),
            RemoteFetchContext {
                mode: ProfileFetchMode::Auto,
                core_running: true,
                mixed_port: closed_port,
                fake_ip_dns: None,
            },
            TEST_REMOTE_URL_POLICY,
        )
        .await
        .expect("auto mode should fall back to direct on proxy connect error");
        assert!(body.contains("MATCH,DIRECT"));
        server.await.unwrap();

        let err = fetch_remote_profile_with_policy(
            &format!("http://127.0.0.1:{closed_port}/sub?token=leaked-token-xyz"),
            &BTreeMap::new(),
            RemoteFetchContext {
                mode: ProfileFetchMode::Direct,
                core_running: false,
                mixed_port: 0,
                fake_ip_dns: None,
            },
            TEST_REMOTE_URL_POLICY,
        )
        .await
        .unwrap_err();
        assert!(!err.contains("leaked-token-xyz"));
    }

    #[tokio::test]
    async fn auto_fetch_does_not_fall_back_on_http_error_status() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            hits_clone.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let _ = socket
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
        });

        let err = fetch_remote_profile_with_policy(
            "http://example.invalid/sub?token=abc",
            &BTreeMap::new(),
            RemoteFetchContext {
                mode: ProfileFetchMode::Auto,
                core_running: true,
                mixed_port: proxy_port,
                fake_ip_dns: None,
            },
            TEST_REMOTE_URL_POLICY,
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(err.contains("403"));
        assert!(!err.contains("token=abc"));
    }

    #[tokio::test]
    async fn auto_fetch_falls_back_to_direct_on_proxy_gateway_status() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        for status in [502u16, 503, 504] {
            let direct_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let direct_addr = direct_listener.local_addr().unwrap();
            let direct_server = tokio::spawn(async move {
                let (mut socket, _) = direct_listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let body = "rules:\n  - MATCH,DIRECT\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });

            let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let proxy_port = proxy_listener.local_addr().unwrap().port();
            let proxy_server = tokio::spawn(async move {
                let (mut socket, _) = proxy_listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status} Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });

            let (body, _) = fetch_remote_profile_with_policy(
                &format!("http://{direct_addr}/sub?token=secret{status}"),
                &BTreeMap::new(),
                RemoteFetchContext {
                    mode: ProfileFetchMode::Auto,
                    core_running: true,
                    mixed_port: proxy_port,
                    fake_ip_dns: None,
                },
                TEST_REMOTE_URL_POLICY,
            )
            .await
            .unwrap_or_else(|err| {
                panic!("auto mode should fall back to direct on proxy {status}: {err}")
            });
            assert!(body.contains("MATCH,DIRECT"));
            proxy_server.await.unwrap();
            direct_server.await.unwrap();
        }
    }

    #[test]
    fn compute_profile_diff_tracks_changes_and_node_drop_warning() {
        let old_yaml = r#"
proxies:
  - { name: A, type: ss }
  - { name: B, type: ss }
  - { name: C, type: ss }
proxy-groups:
  - { name: G1, type: select, proxies: [A, B, C] }
rules:
  - DOMAIN,a.com,G1
  - MATCH,G1
"#;
        let new_yaml = r#"
proxies:
  - { name: A, type: ss }
proxy-groups:
  - { name: G1, type: select, proxies: [A] }
  - { name: G2, type: select, proxies: [A] }
rules:
  - MATCH,G1
"#;
        let diff = compute_profile_diff("prof-1", "Main", old_yaml, new_yaml);
        assert!(diff.has_changes());
        assert!(diff.added_nodes.is_empty());
        assert_eq!(diff.removed_nodes, vec!["B", "C"]);
        assert_eq!(diff.added_groups, vec!["G2"]);
        assert!(diff.removed_groups.is_empty());
        assert_eq!(diff.previous_node_count, 3);
        assert_eq!(diff.current_node_count, 1);
        assert_eq!(diff.rule_count_delta, -1);
        assert!(diff.node_drop_warning);

        let same = compute_profile_diff("prof-1", "Main", old_yaml, old_yaml);
        assert!(!same.has_changes());
        assert!(!same.node_drop_warning);
    }

    #[test]
    fn profile_yaml_backup_roundtrip_and_delete_cleanup() {
        let root =
            std::env::temp_dir().join(format!("vanta-profile-bak-{}", Uuid::new_v4().simple()));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let meta = import_local_profile(
            &paths,
            "Test".into(),
            "proxies:\n  - { name: N1, type: ss }\nrules:\n  - MATCH,DIRECT\n".into(),
        )
        .unwrap();
        assert!(!has_profile_yaml_backup(&paths, &meta.id));
        assert!(validate_profile_id(&format!("{}.yaml.bak", meta.id)).is_err());

        let mut previous_meta = meta.clone();
        previous_meta.used_bytes = 123;
        previous_meta.total_bytes = 456;
        previous_meta.expire_at = Some(1_700_000_000_000);
        write_profile_backup(
            &paths,
            &meta.id,
            "proxies: []\nrules:\n  - MATCH,DIRECT\n",
            &previous_meta,
        )
        .unwrap();
        let loaded = load_profiles(&paths);
        assert!(loaded[0].has_previous_version);

        // Snapshot collection ignores .yaml.bak sidecar files.
        let snap = crate::core::snapshot::export_snapshot(&paths, "dev1", "0.4.1").unwrap();
        assert_eq!(snap.profiles.len(), 1);
        assert!(snap.profiles[0].yaml.contains("N1"));

        let rolled =
            commit_rolled_back_profile(&paths, &meta.id, "proxies: []\nrules:\n  - MATCH,DIRECT\n")
                .unwrap();
        assert!(!rolled.has_previous_version);
        assert_eq!(rolled.node_count, 0);
        assert_eq!(rolled.used_bytes, 123);
        assert_eq!(rolled.total_bytes, 456);
        assert_eq!(rolled.expire_at, Some(1_700_000_000_000));
        assert!(!has_profile_yaml_backup(&paths, &meta.id));
        assert!(!paths.profile_yaml_backup_meta(&meta.id).exists());

        write_profile_yaml_backup(&paths, &meta.id, "proxies: []\n").unwrap();
        let snapshot = capture_profile_deletion_snapshot(&paths, &meta.id).unwrap();
        delete_profile(&paths, &meta.id).unwrap();
        assert!(!paths.profile_yaml_backup(&meta.id).exists());
        assert!(load_profiles(&paths).iter().all(|p| p.id != meta.id));

        restore_deleted_profile(&snapshot).unwrap();
        assert_eq!(
            read_profile_yaml(&paths, &meta.id).unwrap(),
            "proxies: []\nrules:\n  - MATCH,DIRECT\n"
        );
        assert_eq!(
            fs::read_to_string(paths.profile_yaml_backup(&meta.id)).unwrap(),
            "proxies: []\n"
        );
        assert_eq!(load_profiles(&paths).len(), 1);
        assert_eq!(load_profiles(&paths)[0].id, meta.id);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn profile_yaml_and_backup_are_owner_only_and_refresh_rolls_back_on_index_failure() {
        use std::os::unix::fs::PermissionsExt;

        let root =
            std::env::temp_dir().join(format!("vanta-profile-tx-{}", Uuid::new_v4().simple()));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let meta = import_local_profile(
            &paths,
            "Test".into(),
            "proxies:\n  - { name: N1, type: ss, password: secret }\nrules:\n  - MATCH,DIRECT\n"
                .into(),
        )
        .unwrap();
        let mode = fs::metadata(paths.profile_yaml(&meta.id))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o600,
            "raw profile YAML must not be group/world readable"
        );
        let previous_yaml = read_profile_yaml(&paths, &meta.id).unwrap();
        let previous_meta = load_profiles(&paths)[0].clone();

        // Make only the index directory read-only: YAML subdirectory stays writable,
        // so the YAML write succeeds and the subsequent index write must roll it back.
        fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();
        let result = commit_refreshed_remote_profile(
            &paths,
            &meta.id,
            "proxies: []\nrules:\n  - MATCH,DIRECT\n".into(),
            ProfileUserInfo::default(),
        );
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            result.is_err(),
            "read-only index directory must fail the refresh"
        );
        assert_eq!(read_profile_yaml(&paths, &meta.id).unwrap(), previous_yaml);
        let after = load_profiles(&paths);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].updated_at, previous_meta.updated_at);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_backup_meta_write_restores_the_previous_backup_yaml() {
        let root =
            std::env::temp_dir().join(format!("vanta-profile-bak-tx-{}", Uuid::new_v4().simple()));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let meta = import_local_profile(
            &paths,
            "Test".into(),
            "proxies: []\nrules:\n  - MATCH,DIRECT\n".into(),
        )
        .unwrap();
        write_profile_yaml_backup(&paths, &meta.id, "old-backup").unwrap();
        let meta_path = paths.profile_yaml_backup_meta(&meta.id);
        // A directory at the meta path makes the second atomic rename fail.
        fs::create_dir_all(&meta_path).unwrap();
        let result = write_profile_backup(&paths, &meta.id, "new-backup", &meta);
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(paths.profile_yaml_backup(&meta.id)).unwrap(),
            "old-backup"
        );
        let _ = fs::remove_dir_all(root);
    }
}
