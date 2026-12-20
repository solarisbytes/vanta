use crate::core::storage::{JsonFile, LoadOutcome};
use crate::t;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};
use url::Url;

pub const DEFAULT_RELEASE_ENDPOINT: &str =
    "https://github.com/solarisbytes/vanta/releases/latest/download/latest.json";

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
    fn release_notes_are_trimmed_and_bounded() {
        assert_eq!(bounded_notes(Some("  \n ")), None);
        let long = "x".repeat(MAX_RELEASE_NOTES_CHARS + 10);
        let result = bounded_notes(Some(&long)).expect("notes");
        assert_eq!(result.chars().count(), MAX_RELEASE_NOTES_CHARS);
    }
}
