use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub profiles_dir: PathBuf,
    pub settings_file: PathBuf,
    pub overrides_file: PathBuf,
    pub overrides_v1_backup_file: PathBuf,
    pub overrides_migration_report_file: PathBuf,
    pub ui_state_file: PathBuf,
    pub profiles_index: PathBuf,
    pub runtime_yaml: PathBuf,
    pub runtime_temp_yaml: PathBuf,
    pub pid_file: PathBuf,
    pub backup_file: PathBuf,
    pub restore_journal_file: PathBuf,
    pub local_backup_dir: PathBuf,
    pub alert_state_file: PathBuf,
    pub sources_file: PathBuf,
    pub sources_dir: PathBuf,
    pub startup_guard_file: PathBuf,
    pub crash_log_file: PathBuf,
}

impl AppPaths {
    pub fn resolve(app_data_dir: PathBuf) -> Result<Self, String> {
        let profiles_dir = app_data_dir.join("profiles");
        fs::create_dir_all(&profiles_dir)
            .map_err(|e| format!("Failed to create app config directory: {e}"))?;

        Ok(Self {
            settings_file: app_data_dir.join("settings.json"),
            overrides_file: app_data_dir.join("overrides.json"),
            overrides_v1_backup_file: app_data_dir.join("overrides.v1.bak.json"),
            overrides_migration_report_file: app_data_dir.join("overrides.migration-report.json"),
            ui_state_file: app_data_dir.join("ui-state.json"),
            profiles_index: app_data_dir.join("profiles.json"),
            runtime_yaml: app_data_dir.join("runtime.yaml"),
            runtime_temp_yaml: app_data_dir.join("runtime.temp.yaml"),
            pid_file: app_data_dir.join("mihomo.pid"),
            backup_file: app_data_dir.join("backup.json"),
            restore_journal_file: app_data_dir.join("restore-journal.json"),
            local_backup_dir: app_data_dir.join("backup-local"),
            alert_state_file: app_data_dir.join("alert-state.json"),
            sources_file: app_data_dir.join("sources.json"),
            sources_dir: app_data_dir.join("sources"),
            startup_guard_file: app_data_dir.join("startup-guard.json"),
            crash_log_file: app_data_dir.join("crash.log"),
            profiles_dir,
            root: app_data_dir,
        })
    }

    pub fn profile_yaml(&self, id: &str) -> PathBuf {
        self.profiles_dir.join(format!("{id}.yaml"))
    }

    pub fn profile_yaml_backup(&self, id: &str) -> PathBuf {
        self.profiles_dir.join(format!("{id}.yaml.bak"))
    }

    pub fn profile_yaml_backup_meta(&self, id: &str) -> PathBuf {
        self.profiles_dir.join(format!("{id}.yaml.bak.meta.json"))
    }

    pub fn profile_overrides(&self, id: &str) -> PathBuf {
        self.profiles_dir.join(format!("{id}.overrides.json"))
    }

    /// Location of the downloaded / self-updated Mihomo binary under the app data dir.
    ///
    /// The app bundle is code-signed and must never be modified at runtime, so the core
    /// (first-run download and later updates) always lives in user space.
    pub fn managed_binary_path(&self) -> PathBuf {
        self.root.join("bin").join(sidecar_binary_name())
    }
}

/// Locate the Mihomo sidecar binary in order:
/// 1. The downloaded/self-updated binary in the app data dir (takes precedence once updated)
/// 2. Bundled sidecar next to the executable, or the dev workspace binaries dir (debug)
/// 3. System PATH (`mihomo` or `clash-meta`, debug builds only)
pub fn discover_mihomo_binary(data_root: Option<&Path>) -> Option<PathBuf> {
    if let Some(root) = data_root {
        let candidate = root.join("bin").join(sidecar_binary_name());
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }

    if let Some(bundled) = discover_bundled_mihomo_binary() {
        return Some(bundled);
    }

    // Shipped apps must only run the managed/self-updated core or the bundled
    // sidecar, never an arbitrary binary picked up from PATH.
    #[cfg(debug_assertions)]
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for bin in ["mihomo", "clash-meta"] {
                let candidate = dir.join(bin);
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }

    None
}

/// Locate the Mihomo binary shipped inside the signed app bundle (next to the
/// current executable), plus the dev workspace binaries dir in debug builds.
/// Never consults the app data dir or PATH.
pub fn discover_bundled_mihomo_binary() -> Option<PathBuf> {
    let target_name = sidecar_binary_name();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                dir.join(&target_name),
                dir.join(format!("mihomo{}", std::env::consts::EXE_SUFFIX)),
                dir.join("binaries").join(&target_name),
            ] {
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    if let Ok(cwd) = std::env::current_dir() {
        for base in [cwd.join("binaries"), cwd.join("src-tauri").join("binaries")] {
            let candidate = base.join(&target_name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn sidecar_binary_name() -> String {
    let arch = std::env::consts::ARCH;
    let os = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "windows" => "pc-windows-msvc",
        "linux" => "unknown-linux-gnu",
        other => other,
    };
    if cfg!(target_os = "windows") {
        format!("mihomo-{arch}-{os}.exe")
    } else {
        format!("mihomo-{arch}-{os}")
    }
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}
