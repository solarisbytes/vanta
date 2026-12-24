use crate::core::paths::AppPaths;
use crate::core::storage::{JsonFile, LoadOutcome};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STARTUP_GUARD_VERSION: u32 = 1;
pub const FAILURE_WINDOW_MS: i64 = 10 * 60 * 1000;
pub const FAILURE_THRESHOLD: u32 = 3;
pub const STABLE_UPTIME_MS: i64 = 30_000;

fn default_version() -> u32 {
    STARTUP_GUARD_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartupGuard {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub first_failure_at: i64,
    #[serde(default)]
    pub last_failure_at: i64,
    #[serde(default)]
    pub last_reason: Option<String>,
    #[serde(default)]
    pub safe_mode: bool,
    #[serde(default)]
    pub safe_mode_entered_at: i64,
}

impl Default for StartupGuard {
    fn default() -> Self {
        Self {
            version: STARTUP_GUARD_VERSION,
            consecutive_failures: 0,
            first_failure_at: 0,
            last_failure_at: 0,
            last_reason: None,
            safe_mode: false,
            safe_mode_entered_at: 0,
        }
    }
}

impl StartupGuard {
    pub fn load(path: &Path) -> Self {
        let file = JsonFile::standard(path);
        match file.load::<StartupGuard>() {
            LoadOutcome::Ok(guard) | LoadOutcome::Recovered { value: guard, .. } => guard,
            LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        JsonFile::standard(path).save(self)
    }

    pub fn record_failure(&mut self, reason: &str, now: i64) -> bool {
        let window_expired = self.first_failure_at == 0
            || now < self.first_failure_at
            || now.saturating_sub(self.first_failure_at) > FAILURE_WINDOW_MS;
        if window_expired {
            self.first_failure_at = now;
            self.consecutive_failures = 0;
        }
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.last_failure_at = now;
        self.last_reason = Some(reason.to_string());
        if self.consecutive_failures >= FAILURE_THRESHOLD && !self.safe_mode {
            self.safe_mode = true;
            self.safe_mode_entered_at = now;
            return true;
        }
        false
    }

    pub fn enter_safe_mode(&mut self, reason: &str, now: i64) {
        self.safe_mode = true;
        self.safe_mode_entered_at = now;
        self.last_reason = Some(reason.to_string());
    }

    pub fn record_stable_success(&mut self) {
        self.consecutive_failures = 0;
        self.first_failure_at = 0;
        self.last_failure_at = 0;
        self.last_reason = None;
        self.safe_mode = false;
        self.safe_mode_entered_at = 0;
    }

    pub fn clear_safe_mode(&mut self) {
        self.consecutive_failures = 0;
        self.first_failure_at = 0;
        self.last_failure_at = 0;
        self.last_reason = None;
        self.safe_mode = false;
        self.safe_mode_entered_at = 0;
    }
}

pub fn load_for_paths(paths: &AppPaths) -> StartupGuard {
    StartupGuard::load(&paths.startup_guard_file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_guard_path() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vanta-guard-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("startup-guard.json")
    }

    #[test]
    fn three_failures_within_window_enter_safe_mode() {
        let mut guard = StartupGuard::default();
        assert!(!guard.record_failure("core-start-failed", 1_000));
        assert!(!guard.record_failure("core-start-failed", 2_000));
        assert!(guard.record_failure("core-start-failed", 3_000));
        assert!(guard.safe_mode);
        assert_eq!(guard.consecutive_failures, 3);
    }

    #[test]
    fn failures_outside_window_reset_streak() {
        let mut guard = StartupGuard::default();
        assert!(!guard.record_failure("core-start-failed", 0));
        assert!(!guard.record_failure("core-start-failed", 1_000));
        assert!(!guard.record_failure("core-start-failed", FAILURE_WINDOW_MS + 1_001));
        assert!(!guard.safe_mode);
        assert_eq!(guard.consecutive_failures, 1);
    }

    #[test]
    fn stable_success_clears_streak_and_safe_mode() {
        let mut guard = StartupGuard::default();
        guard.record_failure("a", 1);
        guard.record_failure("a", 2);
        guard.record_failure("a", 3);
        assert!(guard.safe_mode);
        guard.record_stable_success();
        assert!(!guard.safe_mode);
        assert_eq!(guard.consecutive_failures, 0);
        assert!(guard.last_reason.is_none());
    }

    #[test]
    fn explicit_safe_mode_round_trips_atomically() {
        let path = temp_guard_path();
        let mut guard = StartupGuard::default();
        guard.enter_safe_mode("cli-safe-mode", 42);
        guard.save(&path).unwrap();
        let loaded = StartupGuard::load(&path);
        assert!(loaded.safe_mode);
        assert_eq!(loaded.last_reason.as_deref(), Some("cli-safe-mode"));
        assert_eq!(loaded.safe_mode_entered_at, 42);
    }
}
