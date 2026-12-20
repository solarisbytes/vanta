use crate::core::config_engine::count_yaml_entities;
use crate::core::models::{AppSettings, ProfileMeta, UiState};
use crate::core::paths::AppPaths;
use crate::core::storage::{atomic_write_text, JsonFile, LoadOutcome};
use crate::t;
use chrono::Utc;
use reqwest::header::{HeaderName, HeaderValue};
use std::collections::BTreeMap;
use std::fs;
use uuid::Uuid;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SubscriptionUserInfo {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    pub expire_sec: Option<i64>,
}

/// Parse `Subscription-Userinfo` header: e.g. `upload=1024; download=2048; total=107374182400; expire=1790000000`
pub fn parse_subscription_userinfo(header: &str) -> SubscriptionUserInfo {
    let mut info = SubscriptionUserInfo::default();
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

fn validate_profile_id(id: &str) -> Result<(), String> {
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
    crate::core::storage::atomic_write_text(&paths.overrides_v1_backup_file, raw_json, false)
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
    match JsonFile::secret(&paths.profiles_index).load::<Vec<ProfileMeta>>() {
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
    }
}

pub fn save_profiles(paths: &AppPaths, profiles: &[ProfileMeta]) -> Result<(), String> {
    // Subscription URLs and custom headers (often bearer tokens) live here, so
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
    atomic_write_text(&paths.profile_yaml(id), yaml, false)
}

pub(crate) fn validate_remote_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|e| t!("core.profile.invalidSubscriptionUrlDetail", e = e))?;
    match parsed.scheme() {
        "http" | "https" => Ok(()),
        other => Err(t!(
            "core.profile.unsupportedSubscriptionScheme",
            other = other
        )),
    }
}

pub fn validate_subscription_headers(headers: &BTreeMap<String, String>) -> Result<(), String> {
    if headers.len() > 20 {
        return Err(t!("core.profile.customHeadersMax"));
    }
    for (name, value) in headers {
        if name.trim().is_empty() || name.len() > 64 {
            return Err(t!("core.profile.invalidHeaderName", name = name));
        }
        HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| t!("core.profile.invalidHeaderName", name = name))?;
        if value.len() > 1024 || value.contains('\r') || value.contains('\n') {
            return Err(t!("core.profile.invalidHeaderValue", name = name));
        }
        HeaderValue::from_str(value)
            .map_err(|_| t!("core.profile.invalidHeaderValue", name = name))?;
    }
    Ok(())
}

const MAX_SUBSCRIPTION_BYTES: usize = 16 * 1024 * 1024;
const MAX_SUBSCRIPTION_REDIRECTS: usize = 5;

fn is_same_origin(a: &reqwest::Url, b: &reqwest::Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str().map(|h| h.to_ascii_lowercase())
            == b.host_str().map(|h| h.to_ascii_lowercase())
        && a.port_or_known_default() == b.port_or_known_default()
}

pub async fn fetch_remote_subscription(
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<(String, SubscriptionUserInfo), String> {
    validate_remote_url(url)?;
    validate_subscription_headers(headers)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("clash-verge/v2.0.0 mihomo/1.19")
        .build()
        .map_err(|e| t!("core.profile.createHttpClientFailed", e = e))?;

    let mut current_url =
        reqwest::Url::parse(url).map_err(|e| t!("core.profile.invalidSubscriptionUrl", e = e))?;
    let mut send_custom_headers = true;
    let mut response = None;

    for hop in 0..=MAX_SUBSCRIPTION_REDIRECTS {
        let mut request = client.get(current_url.clone());
        if send_custom_headers {
            for (name, value) in headers {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let resp = request
            .send()
            .await
            .map_err(|e| t!("core.profile.fetchSubscriptionFailed", e = e))?;

        if resp.status().is_redirection() {
            if hop == MAX_SUBSCRIPTION_REDIRECTS {
                return Err(t!("core.profile.tooManyRedirects"));
            }
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| t!("core.profile.redirectMissingLocation"))?;
            let next_url = current_url
                .join(location)
                .map_err(|e| t!("core.profile.invalidRedirectUrl", e = e))?;
            validate_remote_url(next_url.as_str())?;
            if !is_same_origin(&current_url, &next_url) {
                send_custom_headers = false;
            }
            current_url = next_url;
            continue;
        }
        response = Some(resp);
        break;
    }

    let response = response.ok_or_else(|| t!("core.profile.tooManyRedirects"))?;

    if !response.status().is_success() {
        return Err(t!(
            "core.profile.subscriptionHttpStatus",
            arg0 = response.status()
        ));
    }

    let userinfo = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .map(parse_subscription_userinfo)
        .unwrap_or_default();

    let raw_bytes = crate::core::read_response_bytes_limited(
        response,
        MAX_SUBSCRIPTION_BYTES,
        || {
            t!(
                "core.profile.subscriptionTooLarge",
                max = MAX_SUBSCRIPTION_BYTES / (1024 * 1024)
            )
        },
        |e| t!("core.profile.readSubscriptionContentFailed", e = e),
    )
    .await?;
    let body = String::from_utf8(raw_bytes)
        .map_err(|e| t!("core.profile.readSubscriptionContentFailed", e = e))?;

    // Basic YAML sanity check before saving
    serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&body)
        .map_err(|e| t!("core.profile.fetchedNotVantaYaml", e = e))?;

    Ok((body, userinfo))
}

pub async fn import_remote_profile(
    paths: &AppPaths,
    url: String,
    name: Option<String>,
    headers: BTreeMap<String, String>,
) -> Result<ProfileMeta, String> {
    let trimmed_url = url.trim().to_string();
    validate_subscription_headers(&headers)?;
    let (body, userinfo) = fetch_remote_subscription(&trimmed_url, &headers).await?;
    let (node_count, rule_count) = count_yaml_entities(&body);

    let id = format!("prof-{}", Uuid::new_v4().simple());
    write_profile_yaml(paths, &id, &body)?;

    let display_name = name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            trimmed_url
                .split("://")
                .nth(1)
                .and_then(|s| s.split('/').next())
                .map(str::to_string)
                .unwrap_or_else(|| t!("core.profile.remoteProfile"))
        });

    let meta = ProfileMeta {
        id,
        name: display_name,
        url: Some(trimmed_url),
        headers,
        profile_type: "remote".to_string(),
        updated_at: Utc::now().timestamp_millis(),
        used_bytes: userinfo.upload.saturating_add(userinfo.download),
        total_bytes: userinfo.total,
        expire_at: userinfo.expire_sec.map(|s| s * 1000),
        node_count,
        rule_count,
    };

    let mut profiles = load_profiles(paths);
    profiles.insert(0, meta.clone());
    save_profiles(paths, &profiles)?;
    Ok(meta)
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
        profile_type: "local".to_string(),
        updated_at: Utc::now().timestamp_millis(),
        used_bytes: 0,
        total_bytes: 0,
        expire_at: None,
        node_count,
        rule_count,
    };

    let mut profiles = load_profiles(paths);
    profiles.insert(0, meta.clone());
    save_profiles(paths, &profiles)?;
    Ok(meta)
}

pub async fn refresh_remote_profile(paths: &AppPaths, id: &str) -> Result<ProfileMeta, String> {
    validate_profile_id(id)?;
    let mut profiles = load_profiles(paths);
    let idx = profiles
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;

    let url = profiles[idx]
        .url
        .clone()
        .ok_or_else(|| t!("core.profile.localProfileNoRemoteUpdate"))?;

    let headers = profiles[idx].headers.clone();
    let (body, userinfo) = fetch_remote_subscription(&url, &headers).await?;
    let (node_count, rule_count) = count_yaml_entities(&body);
    write_profile_yaml(paths, id, &body)?;

    let target = &mut profiles[idx];
    target.updated_at = Utc::now().timestamp_millis();
    target.used_bytes = userinfo.upload.saturating_add(userinfo.download);
    target.total_bytes = userinfo.total;
    target.expire_at = userinfo.expire_sec.map(|s| s * 1000);
    target.node_count = node_count;
    target.rule_count = rule_count;

    let updated = target.clone();
    save_profiles(paths, &profiles)?;
    Ok(updated)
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
                return Err(t!("core.profile.remoteSubscriptionUrlEmpty"));
            }
            validate_remote_url(&trimmed_url)?;
            profiles[idx].url = Some(trimmed_url);
        }
        if let Some(headers) = headers {
            validate_subscription_headers(&headers)?;
            profiles[idx].headers = headers;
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
    fn parses_full_userinfo_header() {
        let h = "upload=1048576; download=2097152; total=107374182400; expire=1790000000";
        let info = parse_subscription_userinfo(h);
        assert_eq!(info.upload, 1_048_576);
        assert_eq!(info.download, 2_097_152);
        assert_eq!(info.total, 107_374_182_400);
        assert_eq!(info.expire_sec, Some(1_790_000_000));
    }

    #[test]
    fn tolerates_partial_or_malformed_userinfo() {
        let h = "download=512; expire=invalid; foo=bar";
        let info = parse_subscription_userinfo(h);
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
    fn validates_custom_subscription_headers() {
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_string(), "Bearer token".to_string());
        headers.insert("X-Custom".to_string(), "value".to_string());
        assert!(validate_subscription_headers(&headers).is_ok());

        let mut bad_name = BTreeMap::new();
        bad_name.insert("Bad Header".to_string(), "v".to_string());
        assert!(validate_subscription_headers(&bad_name).is_err());

        let mut bad_value = BTreeMap::new();
        bad_value.insert("X-Test".to_string(), "line1\r\nline2".to_string());
        assert!(validate_subscription_headers(&bad_value).is_err());
    }

    #[test]
    fn rejects_non_http_subscription_urls() {
        assert!(validate_remote_url("https://example.com/sub").is_ok());
        assert!(validate_remote_url("http://127.0.0.1:8080/sub").is_ok());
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
}
