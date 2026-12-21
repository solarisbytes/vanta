use crate::core::storage::{JsonFile, LoadOutcome};
use crate::t;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, SystemTime};
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};
use url::Url;

pub const DEFAULT_RELEASE_ENDPOINT: &str =
    "https://github.com/solarisbytes/vanta/releases/latest/download/latest.json";

/// Only update leftovers idle for at least this long are removed, so a concurrent
/// instance that is in the middle of an update is left alone.
const STALE_UPDATE_ARTIFACT_AGE: Duration = Duration::from_secs(60 * 60);

/// Keep persisted release notes bounded even if a release body is unexpectedly huge.
const MAX_RELEASE_NOTES_CHARS: usize = 8_000;

/// Persisted result of the last successful desktop app update check.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateState {
    #[serde(default)]
    pub last_checked_at: i64,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub release_notes: Option<String>,
    #[serde(default)]
    pub release_date: Option<i64>,
}

pub fn endpoint_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(value) = std::env::var("VANTA_APP_UPDATE_ENDPOINT") {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return value;
        }
    }
    DEFAULT_RELEASE_ENDPOINT.to_string()
}

fn state_file(root: &Path) -> JsonFile {
    JsonFile::standard(root.join("app-update.json"))
}

pub fn load_state(root: &Path) -> AppUpdateState {
    match state_file(root).load() {
        LoadOutcome::Ok(state) | LoadOutcome::Recovered { value: state, .. } => state,
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => AppUpdateState::default(),
    }
}

pub fn save_state(root: &Path, state: &AppUpdateState) -> Result<(), String> {
    state_file(root).save(state)
}

fn bounded_notes(body: Option<&str>) -> Option<String> {
    let trimmed = body?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_RELEASE_NOTES_CHARS).collect())
}

/// Record a successful check. A `None` update clears the previous release details.
pub fn persist_check(
    root: &Path,
    current_version: &str,
    update: Option<&Update>,
) -> Result<AppUpdateState, String> {
    let mut state = load_state(root);
    state.last_checked_at = Utc::now().timestamp_millis();
    if let Some(update) = update {
        state.latest_version = Some(update.version.clone());
        state.release_notes = bounded_notes(update.body.as_deref());
        state.release_date = update.date.map(|date| date.unix_timestamp());
    } else {
        state.latest_version = Some(current_version.to_string());
        state.release_notes = None;
        state.release_date = None;
    }
    save_state(root, &state)?;
    Ok(state)
}

pub fn error_message(error: &tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error as E;
    match error {
        E::EmptyEndpoints => t!("updater.app.noAppUpdateSource"),
        E::ReleaseNotFound => {
            t!("updater.app.updateManifestMissing")
        }
        E::TargetNotFound(target) => {
            t!(
                "updater.app.latestUnsupportedPlatformTarget",
                target = target
            )
        }
        E::TargetsNotFound(targets) => {
            t!(
                "updater.app.latestUnsupportedPlatformArg",
                arg0 = targets.join(", ")
            )
        }
        E::Network(message) => t!("updater.app.appUpdateDownloadFailed", message = message),
        E::Reqwest(err) => t!("updater.app.checkAppUpdateFailed", err = err),
        E::Minisign(_) => t!("updater.app.appUpdateSignatureInvalid"),
        E::InsecureTransportProtocol => t!("updater.app.appUpdateUrlNotHttps"),
        E::SignedVersionMismatch { .. } | E::MissingSignedVersion => {
            t!("updater.app.appUpdateSignatureMismatch")
        }
        E::AuthenticationFailed => t!("updater.app.appUpdateAuthorizationCancelled"),
        other => t!("updater.app.appUpdateFailed", other = other),
    }
}

/// Remove leftovers from previous desktop updates so they do not accumulate:
///
/// - staging binaries left by an interrupted core update (`bin/.mihomo-staging-*`)
/// - the Windows installer temp dirs/files the updater plugin creates under
///   `%TEMP%` (`Vanta-<version>-updater-*` / `Vanta-<version>-installer*`); the
///   plugin exits the process without running its temp cleanup, so they stay behind.
///
/// Best effort: only entries untouched for over an hour are removed, so a
/// concurrent instance that is mid-update is never disturbed; locked entries are
/// left for a later launch.
pub fn cleanup_stale_update_artifacts(root: &Path) {
    cleanup_stale_update_artifacts_in(root, &std::env::temp_dir());
}

fn cleanup_stale_update_artifacts_in(root: &Path, temp_dir: &Path) {
    let now = SystemTime::now();
    let active_staging = format!(".mihomo-staging-{}", std::process::id());
    if let Ok(entries) = std::fs::read_dir(root.join("bin")) {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name.starts_with(".mihomo-staging-")
                && name != active_staging
                && is_stale_entry(&entry, now)
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let Ok(entries) = std::fs::read_dir(temp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !is_vanta_updater_artifact(name) || !is_stale_entry(&entry, now) {
            continue;
        }
        remove_entry(&entry);
    }
}

fn remove_entry(entry: &std::fs::DirEntry) {
    let path = entry.path();
    match entry.file_type() {
        Ok(kind) if kind.is_dir() => {
            let _ = std::fs::remove_dir_all(path);
        }
        Ok(_) => {
            let _ = std::fs::remove_file(path);
        }
        Err(_) => {}
    }
}

fn is_stale_entry(entry: &std::fs::DirEntry, now: SystemTime) -> bool {
    entry
        .metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| now.duration_since(modified).ok())
        .is_some_and(|age| age >= STALE_UPDATE_ARTIFACT_AGE)
}

/// Matches the updater plugin's temp names for this app only:
/// `Vanta-<version>-updater-<rand>` and `Vanta-<version>-installer.<ext>`.
fn is_vanta_updater_artifact(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Vanta-") else {
        return false;
    };
    rest.split_once("-updater-")
        .or_else(|| rest.split_once("-installer"))
        .is_some_and(|(version, _)| is_version_like(version))
}

fn is_version_like(version: &str) -> bool {
    // `X.Y` or `X.Y.Z`, optionally followed by `-prerelease`/`+build` metadata.
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    (2..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// Ask the configured update endpoint for a newer signed desktop release.
pub async fn check_for_update(app: &AppHandle) -> Result<Option<Update>, String> {
    let endpoint =
        Url::parse(&endpoint_url()).map_err(|e| t!("updater.app.invalidAppUpdateUrl", e = e))?;
    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|e| error_message(&e))?
        .build()
        .map_err(|e| error_message(&e))?;
    updater.check().await.map_err(|e| error_message(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn state_round_trips() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-app-updater-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        let state = AppUpdateState {
            last_checked_at: 123,
            latest_version: Some("0.2.0".to_string()),
            release_notes: Some("notes".to_string()),
            release_date: Some(456),
        };
        save_state(&dir, &state).expect("save");
        let loaded = load_state(&dir);
        assert_eq!(loaded.last_checked_at, 123);
        assert_eq!(loaded.latest_version.as_deref(), Some("0.2.0"));
        assert_eq!(loaded.release_notes.as_deref(), Some("notes"));
        assert_eq!(loaded.release_date, Some(456));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_removes_only_stale_update_artifacts() {
        use std::time::{Duration, SystemTime};

        fn age_path(path: &Path) {
            let file = fs::File::open(path).expect("open for mtime");
            file.set_modified(SystemTime::now() - Duration::from_secs(2 * 60 * 60))
                .expect("set mtime");
        }

        let dir = std::env::temp_dir().join(format!(
            "vanta-app-updater-cleanup-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let root = dir.join("root");
        let temp = dir.join("temp");
        fs::create_dir_all(root.join("bin")).expect("mkdir bin");
        fs::create_dir_all(&temp).expect("mkdir temp");

        let old_staging = root.join("bin/.mihomo-staging-99999");
        fs::write(&old_staging, b"x").expect("old staging");
        age_path(&old_staging);
        let fresh_staging = root.join("bin/.mihomo-staging-99998");
        fs::write(&fresh_staging, b"x").expect("fresh staging");
        let active = root
            .join("bin")
            .join(format!(".mihomo-staging-{}", std::process::id()));
        fs::write(&active, b"x").expect("active staging");
        age_path(&active);
        let managed = root.join("bin/mihomo-darwin-arm64");
        fs::write(&managed, b"x").expect("managed core");
        age_path(&managed);

        let old_installer = temp.join("Vanta-0.4.1-installer.exe");
        fs::write(&old_installer, b"x").expect("old installer");
        age_path(&old_installer);
        let fresh_updater = temp.join("Vanta-0.4.2-updater-fresh");
        fs::create_dir_all(&fresh_updater).expect("fresh updater dir");

        #[cfg(unix)]
        let stale_updater = {
            let path = temp.join("Vanta-0.4.1-updater-abc");
            fs::create_dir_all(path.join("nested")).expect("stale updater dir");
            fs::write(path.join("Vanta-0.4.1-installer.exe"), b"x").expect("nested installer");
            age_path(&path);
            path
        };

        fs::write(temp.join("other.txt"), b"x").expect("unrelated file");
        fs::create_dir_all(temp.join("tauri_current_app123")).expect("unrelated dir");
        let lookalike = temp.join("Vanta-notes-installer.txt");
        fs::write(&lookalike, b"x").expect("lookalike");
        age_path(&lookalike);

        cleanup_stale_update_artifacts_in(&root, &temp);

        assert!(!old_staging.exists());
        assert!(fresh_staging.exists());
        assert!(active.exists());
        assert!(managed.exists());
        assert!(!old_installer.exists());
        assert!(fresh_updater.exists());
        #[cfg(unix)]
        assert!(!stale_updater.exists());
        assert!(temp.join("other.txt").exists());
        assert!(temp.join("tauri_current_app123").exists());
        assert!(lookalike.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_ignores_missing_directories() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-app-updater-cleanup-missing-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        cleanup_stale_update_artifacts_in(&dir.join("missing-root"), &dir.join("missing-temp"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_notes_are_trimmed_and_bounded() {
        assert_eq!(bounded_notes(Some("  \n ")), None);
        let long = "x".repeat(MAX_RELEASE_NOTES_CHARS + 10);
        let result = bounded_notes(Some(&long)).expect("notes");
        assert_eq!(result.chars().count(), MAX_RELEASE_NOTES_CHARS);
    }
}
