use crate::core::composer::{self, ComposeOptions, ComposeOutput, ComposedTopology, SourceInput};
use crate::core::config_engine::merge_config_yaml_with_sources;
use crate::core::core_updater;
use crate::core::geodata;
use crate::core::logging::{level_for_mihomo_line, LogPolicy, LogStore};
use crate::core::models::{
    AppSettings, AppUpdateProgress, AppUpdateStatus, CompositionSourceMode, CoreUpdateStatus,
    Diagnostic, GeodataStatus, LegacyOverrideConfigV1, LocalGeodataImportResult, OverrideFileV2,
    ProfileComposition, RuntimeStatus, UiState,
};
use crate::core::paths::{discover_mihomo_binary, AppPaths};
use crate::core::policy;
use crate::core::policy::filter::InfoNodeFilter;
use crate::core::profile_store::{self, OverridesDiskOutcome};
use crate::core::startup_guard::{self, StartupGuard, STABLE_UPTIME_MS};
use crate::core::storage::LoadOutcome;
use crate::core::version::{app_version, is_newer_app_version};
use crate::platform::service;
use crate::platform::system_proxy::{owner_state_path, SystemProxyManager};
use crate::t;
use chrono::Utc;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

const SYSPROXY_PROBE_TTL: Duration = Duration::from_secs(3);
const MODE_PROBE_TTL: Duration = Duration::from_secs(2);
/// Cache window for comparing the service core version with the app-managed core.
const SERVICE_CORE_CHECK_TTL: Duration = Duration::from_secs(30);
/// A config check must never hold the settings/apply path forever. Third-party
/// endpoint-security hooks and a busy disk can stall `mihomo -t` indefinitely.
const VALIDATION_TIMEOUT: Duration = Duration::from_secs(30);

/// Graceful exit state shared between the async `ExitRequested` hook and the
/// final synchronous `Exit` safety net.
const SHUTDOWN_IDLE: u8 = 0;
const SHUTDOWN_RUNNING: u8 = 1;
const SHUTDOWN_DONE: u8 = 2;
/// Bounds so a wedged task can never hang the app exit indefinitely.
const SHUTDOWN_LIFECYCLE_TIMEOUT: Duration = Duration::from_secs(3);
const SHUTDOWN_LOCK_TIMEOUT: Duration = Duration::from_secs(2);
/// Time Mihomo gets to close its TUN device / restore DNS after SIGTERM.
const SHUTDOWN_CORE_GRACE: Duration = Duration::from_secs(3);
/// A repeated quit request is allowed through after this long even if the
/// graceful cleanup has not finished, so a wedged task cannot trap the user in
/// an app that refuses to quit (the sync `Exit` safety net still runs).
const SHUTDOWN_ABORT_GRACE: Duration = Duration::from_secs(12);
/// Timeout for the controller requests used to quiesce traffic before exit.
const SHUTDOWN_CONTROLLER_TIMEOUT: Duration = Duration::from_millis(900);

/// Error returned to callers that try to start or reload the core while the app
/// is shutting down.
fn shutdown_cancelled() -> String {
    t!("core.manager.appShuttingDown")
}

fn should_attempt_auto_fallback(
    automatic: bool,
    tun_enabled: bool,
    fallback_none: bool,
    shutting_down: bool,
    user_stopped: bool,
) -> bool {
    automatic && tun_enabled && fallback_none && !shutting_down && !user_stopped
}

/// Write a secret-bearing runtime/candidate config with owner-only permissions.
/// `mihomo -t` validates the same file later, and `fs::rename` preserves the mode.
fn write_private_config(path: &Path, content: &str) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

/// Restore a Geo database snapshot atomically (temp file + fsync + rename).
fn replace_geodata_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "invalid geodata path".to_string())?;
    let tmp = parent.join(format!(
        ".geodata-restore.{}",
        uuid::Uuid::new_v4().simple()
    ));
    let result = (|| -> std::io::Result<()> {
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

/// Outcome of claiming the one-shot shutdown transition.
#[derive(Debug, PartialEq, Eq)]
pub enum ShutdownGate {
    /// This caller owns the cleanup and must run `shutdown_async`.
    Start,
    /// Another exit request already owns the cleanup; keep the process alive.
    Wait,
    /// Cleanup already finished; the exit may proceed.
    Done,
}

/// True when TUN mode is enabled and the installed privileged service is stale
/// (answers with an older protocol or runs an older core) and should be
/// reinstalled before start. A service that does not answer at all is left for
/// the caller's actionable error, so a broken daemon cannot trigger an
/// authorization prompt on every launch.
fn tun_service_needs_refresh(
    installed: bool,
    available: bool,
    version: Option<&str>,
    core_outdated: bool,
) -> bool {
    installed && ((available && !service::protocol_compatible(available, version)) || core_outdated)
}

/// Decision for a repeated exit request while the graceful cleanup still owns
/// the transition. A wedged cleanup must not trap the user in an app that
/// refuses to quit; the final sync `Exit` safety net still runs.
fn repeated_exit_gate(started_at: Option<Instant>, now: Instant) -> ShutdownGate {
    match started_at {
        Some(at) if now.saturating_duration_since(at) >= SHUTDOWN_ABORT_GRACE => ShutdownGate::Done,
        _ => ShutdownGate::Wait,
    }
}

fn try_lock_with_retry<'a, T>(
    mutex: &'a Mutex<T>,
    timeout: Duration,
) -> Option<tokio::sync::MutexGuard<'a, T>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(guard) = mutex.try_lock() {
            return Some(guard);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[derive(Clone, Copy)]
enum GeodataUpdateMode {
    Bootstrap,
    Auto,
    Manual,
}

/// Only signal a recorded PID when it still belongs to a Mihomo process, so a
/// stale/replaced `mihomo.pid` can never kill an unrelated process.
fn pid_looks_like_mihomo(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("ps")
            .arg("-p")
            .arg(pid.to_string())
            .arg("-o")
            .arg("comm=")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .is_some_and(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .to_lowercase()
                    .contains("mihomo")
            })
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .is_some_and(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .to_lowercase()
                    .contains("mihomo")
            })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// Startup warnings are kept as structured data so they can be rendered in the
/// currently active language every time the runtime status is read.
enum StartupWarning {
    RestoreRolledBack,
    RestoreRollbackFailed(String),
    SettingsRecovered(String),
    SettingsCorrupt { quarantined_file: Option<String> },
    OverridesRecovered,
    OverridesCorrupt,
    OverridesUnsupportedVersion(u32),
    SystemProxyUnverified(String),
}

fn render_startup_warning(warning: &StartupWarning) -> String {
    match warning {
        StartupWarning::RestoreRolledBack => {
            t!("core.manager.unfinishedRestoreRolledBack")
        }
        StartupWarning::RestoreRollbackFailed(err) => {
            t!("core.manager.rollbackInterruptedRestoreFailed", err = err)
        }
        StartupWarning::SettingsRecovered(err) => {
            t!("core.manager.settingsRestoredFromBackup", err = err)
        }
        StartupWarning::SettingsCorrupt { quarantined_file } => {
            let hint = quarantined_file
                .as_ref()
                .map(|name| t!("core.manager.corruptFileBackedUp", n = name))
                .unwrap_or_default();
            t!("core.manager.settingsCorruptFallback", hint = hint)
        }
        StartupWarning::OverridesRecovered => {
            t!("core.manager.overridesRestoredFromBackup")
        }
        StartupWarning::OverridesCorrupt => {
            t!("core.manager.overridesCorruptReset")
        }
        StartupWarning::OverridesUnsupportedVersion(version) => {
            t!("commands.policyConfigNewerVersion", version = version)
        }
        StartupWarning::SystemProxyUnverified(err) => {
            t!("core.manager.systemProxyStateUnverified", err = err)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ComposeCacheKey {
    composition: ProfileComposition,
    profiles: Vec<(String, String, CompositionSourceMode, i64, u64, u64)>,
    policy_names: std::collections::BTreeMap<String, String>,
    probe_url: String,
    info_node_filter: InfoNodeFilter,
}

fn enabled_policy_names(overrides: &OverrideFileV2) -> std::collections::BTreeMap<String, String> {
    overrides
        .policies
        .iter()
        .filter(|p| p.enabled && !p.name.trim().is_empty())
        .map(|p| (p.id.clone(), p.name.trim().to_string()))
        .collect()
}

fn load_enabled_policy_names(paths: &AppPaths) -> std::collections::BTreeMap<String, String> {
    let overrides = match profile_store::load_global_overrides_outcome(paths) {
        LoadOutcome::Ok(o) | LoadOutcome::Recovered { value: o, .. } => o,
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => OverrideFileV2::default(),
    };
    enabled_policy_names(&overrides)
}

fn build_compose_cache_key(
    paths: &AppPaths,
    composition: &ProfileComposition,
    policy_names: &std::collections::BTreeMap<String, String>,
    probe_url: &str,
    info_node_filter: &InfoNodeFilter,
) -> ComposeCacheKey {
    let all_profiles = profile_store::load_profiles(paths);
    let mut entries = Vec::with_capacity(composition.sources.len());
    for source in &composition.sources {
        let meta = all_profiles.iter().find(|p| p.id == source.profile_id);
        let label = meta
            .map(|p| p.name.clone())
            .unwrap_or_else(|| source.profile_id.clone());
        let updated_at = meta.map_or(0, |p| p.updated_at);
        let (mtime_ms, size) = fs::metadata(paths.profile_yaml(&source.profile_id))
            .ok()
            .map(|m| {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis().min(u128::from(u64::MAX)) as u64);
                (mtime, m.len())
            })
            .unwrap_or((0, 0));
        entries.push((
            source.profile_id.clone(),
            label,
            source.mode,
            updated_at,
            mtime_ms,
            size,
        ));
    }
    ComposeCacheKey {
        composition: composition.clone(),
        profiles: entries,
        policy_names: policy_names.clone(),
        probe_url: probe_url.to_string(),
        info_node_filter: info_node_filter.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn compose_sources_with_mode(
    paths: &AppPaths,
    composition: &ProfileComposition,
    yaml_overrides: &std::collections::HashMap<String, String>,
    label_overrides: &std::collections::HashMap<String, String>,
    strict_missing: bool,
    policy_names: &std::collections::BTreeMap<String, String>,
    probe_url: &str,
    info_node_filter: &InfoNodeFilter,
) -> Result<Option<ComposeOutput>, String> {
    if composition.is_empty() {
        return Ok(None);
    }
    let profiles = profile_store::load_profiles(paths);
    let name_by_id: std::collections::HashMap<&str, &str> = profiles
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();

    let mut loaded: Vec<(
        String,
        String,
        CompositionSourceMode,
        String,
        Option<crate::core::models::GroupTargetRef>,
    )> = Vec::with_capacity(composition.sources.len());
    for source in &composition.sources {
        let label = label_overrides
            .get(&source.profile_id)
            .map(String::as_str)
            .or_else(|| name_by_id.get(source.profile_id.as_str()).copied())
            .unwrap_or(source.profile_id.as_str())
            .to_string();
        let raw = if let Some(overridden) = yaml_overrides.get(&source.profile_id) {
            overridden.clone()
        } else {
            match profile_store::read_profile_yaml(paths, &source.profile_id) {
                Ok(yaml) => yaml,
                Err(_) if !strict_missing && composition.sources.len() == 1 => return Ok(None),
                Err(err) => {
                    return Err(t!("core.manager.readProfileFailed", arg0 = label, e = err));
                }
            }
        };
        loaded.push((
            source.profile_id.clone(),
            label,
            source.mode,
            raw,
            source.dialer_proxy.clone(),
        ));
    }

    let inputs: Vec<SourceInput<'_>> = loaded
        .iter()
        .map(|(id, label, mode, raw, dialer_proxy)| SourceInput {
            profile_id: id.as_str(),
            label: label.as_str(),
            mode: *mode,
            raw_yaml: raw.as_str(),
            dialer_proxy: dialer_proxy.as_ref(),
        })
        .collect();

    composer::compose_sources(
        &inputs,
        &ComposeOptions::with_policy_names_and_probe_url(
            policy_names.clone(),
            probe_url.to_string(),
        )
        .with_info_node_filter(info_node_filter.clone()),
    )
    .map(Some)
}

fn perform_v1_migration(
    paths: &AppPaths,
    v1: &LegacyOverrideConfigV1,
    raw_json: &str,
    topology: &ComposedTopology,
) -> Result<(OverrideFileV2, Vec<Diagnostic>), String> {
    // Write backup first; abort migration if backup fails so v1 is never lost.
    profile_store::write_v1_backup_if_absent(paths, raw_json)?;
    let (v2, diags) = policy::migrate::migrate_v1_to_v2(v1, topology);
    profile_store::save_global_overrides(paths, &v2)?;
    if let Err(err) = profile_store::save_migration_report(paths, &diags) {
        eprintln!("[vanta] failed to persist migration report: {err}");
    }
    Ok((v2, diags))
}

fn render_startup_warnings(warnings: &[StartupWarning]) -> Option<String> {
    if warnings.is_empty() {
        return None;
    }
    let parts: Vec<String> = warnings.iter().map(render_startup_warning).collect();
    Some(parts.join(&t!("core.leak.semicolonSeparator")))
}

type ServiceCorePromoter = dyn Fn(&Path, &str) -> Result<(), String> + Send + Sync;
type ServiceCoreRollback = dyn Fn() -> Result<(), String> + Send + Sync;

pub struct CoreManager {
    pub paths: AppPaths,
    pub logs: Arc<LogStore>,
    pub http_client: reqwest::Client,
    pub settings: Mutex<AppSettings>,
    pub ui_state: Mutex<UiState>,
    pub overrides: Mutex<OverrideFileV2>,
    pub sources: Mutex<crate::core::sources::SourcesFile>,
    pub sources_read_only: AtomicBool,
    pub overrides_revision: AtomicU64,
    pub migration_report: Mutex<Option<Vec<Diagnostic>>>,
    pending_v1_migration: Mutex<Option<(LegacyOverrideConfigV1, String)>>,
    compose_cache: std::sync::Mutex<Option<(ComposeCacheKey, ComposeOutput)>>,
    pub system_proxy: Mutex<SystemProxyManager>,
    /// Serialises profile/overrides state mutations with snapshot export and restore.
    pub state_lock: Mutex<()>,
    /// Serialises settings/patch transactions across persistence, side effects,
    /// reload and rollback so an older rollback cannot erase a newer patch.
    pub settings_apply_lock: Mutex<()>,
    /// Serialises manual and scheduled backup/restore operations.
    pub backup_lock: Mutex<()>,
    /// Backup configuration (contains secrets, persisted with 0600 permissions).
    pub backup: Mutex<crate::core::backup::config::BackupConfig>,
    geodata_lock: Mutex<()>,
    core_update_lock: Mutex<()>,
    app_update_lock: Mutex<()>,
    /// Serialises core start/stop transitions so concurrent requests cannot interleave.
    lifecycle_lock: Mutex<()>,
    /// Serialises runtime.temp.yaml synthesis, validation, and atomic swap.
    runtime_build_lock: Mutex<()>,
    app_update_ready_version: Mutex<Option<String>>,
    service_stopper: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    child: Mutex<Option<Child>>,
    core_started_at: Mutex<Option<i64>>,
    running_via_service: Mutex<bool>,
    binary_path: Mutex<Option<PathBuf>>,
    /// `None` until the version of a real core binary has been detected.
    core_version: Mutex<Option<String>>,
    last_error: Mutex<Option<String>>,
    startup_warnings: Mutex<Vec<StartupWarning>>,
    observed_mode_cache: Mutex<Option<(Instant, String)>>,
    service_core_cache: Mutex<Option<(Instant, bool)>>,
    /// Promotes a verified core binary to the root-owned service copy. Injectable so
    /// the update orchestration can be tested without an administrator prompt.
    service_core_promoter: Arc<ServiceCorePromoter>,
    /// Restores the previous root-owned service copy after a failed update.
    service_core_rollback: Arc<ServiceCoreRollback>,
    service_log_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// True when the user explicitly stopped the core; suppresses auto-recovery.
    user_stopped: AtomicBool,
    /// One-shot exit transition state (see `ShutdownGate`).
    shutdown_state: AtomicU8,
    /// When the graceful exit transition started (watchdog for repeated quits).
    shutdown_started_at: std::sync::Mutex<Option<Instant>>,
    startup_guard: Arc<Mutex<StartupGuard>>,
    tun_fallback_reason: Mutex<Option<String>>,
    stable_success_due_at: Mutex<Option<i64>>,
}

struct ValidationOutcome {
    validated_by_core: bool,
    needs_geodata_bootstrap: bool,
}

impl CoreManager {
    pub fn new(paths: AppPaths) -> Self {
        profile_store::harden_existing_profile_permissions(&paths);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(metadata) = fs::symlink_metadata(&paths.runtime_yaml) {
                if metadata.is_file() && metadata.permissions().mode() & 0o077 != 0 {
                    let _ =
                        fs::set_permissions(&paths.runtime_yaml, fs::Permissions::from_mode(0o600));
                }
            }
        }
        let ui_state = profile_store::load_ui_state(&paths);
        crate::core::i18n::set_language(crate::core::i18n::Language::resolve(&ui_state.language));
        let mut warnings: Vec<StartupWarning> = Vec::new();

        // A restore that was interrupted by a crash is rolled back before any profile state is read.
        match crate::core::snapshot::recover_incomplete_restore(&paths) {
            Ok(Some(_)) => warnings.push(StartupWarning::RestoreRolledBack),
            Ok(None) => {}
            Err(err) => {
                eprintln!("[vanta] incomplete restore recovery failed: {err}");
                warnings.push(StartupWarning::RestoreRollbackFailed(err));
            }
        }
        let backup = crate::core::backup::config::load_config(&paths);

        let settings = match profile_store::load_settings_outcome(&paths) {
            LoadOutcome::Ok(s) => s,
            LoadOutcome::Missing => {
                let initial = AppSettings::default();
                // Persist initial settings immediately so generated controller_secret remains stable across restarts.
                let _ = profile_store::save_settings(&paths, &initial);
                initial
            }
            LoadOutcome::Recovered { value, err } => {
                eprintln!("[vanta] settings.json recovered from .bak: {err}");
                warnings.push(StartupWarning::SettingsRecovered(err));
                value
            }
            LoadOutcome::Corrupt { err, quarantined } => {
                eprintln!(
                    "[vanta] settings.json corrupt (quarantined: {:?}): {err}",
                    quarantined
                );
                let quarantined_file = quarantined
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
                warnings.push(StartupWarning::SettingsCorrupt { quarantined_file });
                AppSettings::default()
            }
        };

        let settings = settings.sanitized();

        let mut migration_report: Option<Vec<Diagnostic>> = None;
        let mut pending_v1_migration: Option<(LegacyOverrideConfigV1, String)> = None;
        let overrides = match profile_store::load_global_overrides_disk_outcome(&paths) {
            OverridesDiskOutcome::V2(o) => {
                migration_report = profile_store::load_migration_report(&paths);
                o
            }
            OverridesDiskOutcome::Missing => OverrideFileV2::default(),
            OverridesDiskOutcome::RecoveredV2 { value, err } => {
                eprintln!("[vanta] global overrides recovered from .bak: {err}");
                warnings.push(StartupWarning::OverridesRecovered);
                migration_report = profile_store::load_migration_report(&paths);
                value
            }
            OverridesDiskOutcome::LegacyV1 { config, raw_json } => {
                let candidate_topology = if settings.composition.is_empty() {
                    Ok(ComposedTopology::from_base_yaml())
                } else {
                    compose_sources_with_mode(
                        &paths,
                        &settings.composition,
                        &std::collections::HashMap::new(),
                        &std::collections::HashMap::new(),
                        true,
                        &std::collections::BTreeMap::new(),
                        crate::core::models::effective_delay_test_url(&settings),
                        &InfoNodeFilter::from_settings(&settings),
                    )
                    .and_then(|opt| {
                        opt.map(|out| out.topology)
                            .ok_or_else(|| "empty composed topology".to_string())
                    })
                };
                match candidate_topology {
                    Ok(topology) => {
                        match perform_v1_migration(&paths, &config, &raw_json, &topology) {
                            Ok((v2, diags)) => {
                                if !diags.is_empty() {
                                    migration_report = Some(diags);
                                }
                                v2
                            }
                            Err(err) => {
                                eprintln!("[vanta] v1 overrides migration aborted: {err}");
                                pending_v1_migration = Some((config, raw_json));
                                OverrideFileV2::default()
                            }
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "[vanta] v1 overrides migration deferred (topology unavailable): {err}"
                        );
                        pending_v1_migration = Some((config, raw_json));
                        OverrideFileV2::default()
                    }
                }
            }
            OverridesDiskOutcome::UnsupportedVersion(ver) => {
                eprintln!("[vanta] unsupported overrides version {ver}; leaving file untouched");
                warnings.push(StartupWarning::OverridesUnsupportedVersion(ver));
                OverrideFileV2::default()
            }
            OverridesDiskOutcome::Corrupt { err, quarantined } => {
                eprintln!(
                    "[vanta] global overrides corrupt (quarantined: {:?}): {err}",
                    quarantined
                );
                warnings.push(StartupWarning::OverridesCorrupt);
                OverrideFileV2::default()
            }
        };

        let mut system_proxy_manager = SystemProxyManager::new(owner_state_path(&paths.root));
        let keep_system_proxy = settings.system_proxy.then_some(settings.mixed_port);
        if let Err(err) = system_proxy_manager.recover_on_start(keep_system_proxy) {
            eprintln!("[vanta] system proxy recovery skipped: {err}");
            warnings.push(StartupWarning::SystemProxyUnverified(err));
        }

        let binary = discover_mihomo_binary(Some(&paths.root));

        let logs = Arc::new(LogStore::new(
            &paths.root,
            LogPolicy::from_days(settings.log_retention_days),
        ));
        let startup_guard = startup_guard::load_for_paths(&paths);
        logs.record(
            "info",
            "app",
            &format!(
                "vanta {} started on {} ({})",
                app_version(),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        );
        for warning in &warnings {
            logs.record("warning", "app", &render_startup_warning(warning));
        }

        let http_client = reqwest::Client::builder()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let (sources, sources_read_only) =
            match crate::core::sources::store::load_sources_outcome(&paths) {
                crate::core::sources::store::SourcesLoadOutcome::Ok(file) => (
                    crate::core::sources::store::sanitize_loaded_sources(&paths, file),
                    false,
                ),
                crate::core::sources::store::SourcesLoadOutcome::Recovered { value, err } => {
                    eprintln!("[vanta] sources.json recovered from .bak: {err}");
                    (
                        crate::core::sources::store::sanitize_loaded_sources(&paths, value),
                        false,
                    )
                }
                crate::core::sources::store::SourcesLoadOutcome::Missing => {
                    (crate::core::sources::SourcesFile::default(), false)
                }
                crate::core::sources::store::SourcesLoadOutcome::Corrupt { err } => {
                    eprintln!("[vanta] sources.json corrupt, ignoring: {err}");
                    (crate::core::sources::SourcesFile::default(), false)
                }
                crate::core::sources::store::SourcesLoadOutcome::UnsupportedVersion(version) => {
                    eprintln!(
                    "[vanta] unsupported sources.json version {version}; leaving file untouched"
                );
                    (crate::core::sources::SourcesFile::default(), true)
                }
            };

        Self {
            paths,
            logs,
            http_client,
            settings: Mutex::new(settings),
            ui_state: Mutex::new(ui_state),
            overrides: Mutex::new(overrides),
            sources: Mutex::new(sources),
            sources_read_only: AtomicBool::new(sources_read_only),
            overrides_revision: AtomicU64::new(0),
            migration_report: Mutex::new(migration_report),
            pending_v1_migration: Mutex::new(pending_v1_migration),
            compose_cache: std::sync::Mutex::new(None),
            system_proxy: Mutex::new(system_proxy_manager),
            state_lock: Mutex::new(()),
            settings_apply_lock: Mutex::new(()),
            backup_lock: Mutex::new(()),
            backup: Mutex::new(backup),
            geodata_lock: Mutex::new(()),
            core_update_lock: Mutex::new(()),
            app_update_lock: Mutex::new(()),
            lifecycle_lock: Mutex::new(()),
            runtime_build_lock: Mutex::new(()),
            app_update_ready_version: Mutex::new(None),
            service_stopper: Arc::new(service::service_stop_mihomo),
            child: Mutex::new(None),
            core_started_at: Mutex::new(None),
            running_via_service: Mutex::new(false),
            binary_path: Mutex::new(binary),
            core_version: Mutex::new(None),
            last_error: Mutex::new(None),
            startup_warnings: Mutex::new(warnings),
            observed_mode_cache: Mutex::new(None),
            service_core_cache: Mutex::new(None),
            service_core_promoter: Arc::new(service::replace_installed_core),
            service_core_rollback: Arc::new(service::rollback_installed_core),
            service_log_task: Mutex::new(None),
            user_stopped: AtomicBool::new(false),
            shutdown_state: AtomicU8::new(SHUTDOWN_IDLE),
            shutdown_started_at: std::sync::Mutex::new(None),
            startup_guard: Arc::new(Mutex::new(startup_guard)),
            tun_fallback_reason: Mutex::new(None),
            stable_success_due_at: Mutex::new(None),
        }
    }

    pub async fn is_safe_mode(&self) -> bool {
        self.startup_guard.lock().await.safe_mode
    }

    pub async fn apply_startup_safe_mode(&self, cli_safe_mode: bool) {
        if !cli_safe_mode {
            return;
        }
        let now = Utc::now().timestamp_millis();
        let mut guard = self.startup_guard.lock().await;
        guard.enter_safe_mode("cli-safe-mode", now);
        if let Err(err) = guard.save(&self.paths.startup_guard_file) {
            eprintln!("[vanta] persist startup guard failed: {err}");
        }
        drop(guard);
        self.logs
            .record("warning", "app", "safe mode requested by --safe-mode");
    }

    pub async fn clear_safe_mode(&self) {
        let mut guard = self.startup_guard.lock().await;
        if !guard.safe_mode && guard.consecutive_failures == 0 {
            return;
        }
        guard.clear_safe_mode();
        if let Err(err) = guard.save(&self.paths.startup_guard_file) {
            eprintln!("[vanta] persist startup guard failed: {err}");
        }
        drop(guard);
        self.logs.record("info", "app", "safe mode cleared");
    }

    pub async fn maybe_record_stable_success(&self) {
        let due = {
            let mut due = self.stable_success_due_at.lock().await;
            match *due {
                Some(at) if Utc::now().timestamp_millis() >= at => {
                    *due = None;
                    true
                }
                _ => false,
            }
        };
        if !due {
            return;
        }
        if self.is_user_stopped() || self.is_shutting_down() {
            return;
        }
        if self.core_started_at.lock().await.is_none() || !self.status().await.core_running {
            return;
        }
        let mut guard = self.startup_guard.lock().await;
        if guard.consecutive_failures == 0 && !guard.safe_mode {
            return;
        }
        guard.record_stable_success();
        if let Err(err) = guard.save(&self.paths.startup_guard_file) {
            eprintln!("[vanta] persist startup guard failed: {err}");
        }
        drop(guard);
        self.logs
            .record("info", "app", "core stable; startup guard cleared");
    }

    async fn mark_stable_success_due(&self) {
        if self.status().await.core_running {
            *self.stable_success_due_at.lock().await =
                Some(Utc::now().timestamp_millis() + STABLE_UPTIME_MS);
        }
    }

    pub async fn record_start_failure(&self, reason: &str) {
        *self.stable_success_due_at.lock().await = None;
        let now = Utc::now().timestamp_millis();
        let entered = {
            let mut guard = self.startup_guard.lock().await;
            let entered = guard.record_failure(reason, now);
            if let Err(err) = guard.save(&self.paths.startup_guard_file) {
                eprintln!("[vanta] persist startup guard failed: {err}");
            }
            entered
        };
        self.logs
            .record("error", "app", &format!("core start failed: {reason}"));
        if entered {
            self.logs.record(
                "error",
                "app",
                "startup safe mode entered after repeated failures",
            );
        }
    }

    pub async fn tun_fallback_reason(&self) -> Option<String> {
        self.tun_fallback_reason.lock().await.clone()
    }

    pub async fn set_tun_fallback_reason(&self, reason: Option<String>) {
        let mut guard = self.tun_fallback_reason.lock().await;
        if let Some(reason) = &reason {
            self.logs.record(
                "warning",
                "app",
                &format!("tun fallback to non-tun core: {reason}"),
            );
        }
        *guard = reason;
    }

    pub fn mark_user_stopped(&self, stopped: bool) {
        self.user_stopped.store(stopped, Ordering::Relaxed);
    }

    pub fn is_user_stopped(&self) -> bool {
        self.user_stopped.load(Ordering::Relaxed)
    }

    pub async fn set_last_error(&self, message: Option<String>) {
        *self.last_error.lock().await = message;
    }

    pub async fn invalidate_service_core_cache(&self) {
        *self.service_core_cache.lock().await = None;
    }

    /// Verify a self-updated core against the signed manifest (the verified cache
    /// allows offline checks), then install the privileged service. Without a
    /// signed hash the installer falls back to the bundled sidecar, which is
    /// already covered by the app bundle's signature.
    pub async fn install_service_verified(&self) -> Result<(), String> {
        let app_data_dir = self.paths.root.clone();
        let trusted_core_sha = core_updater::trusted_managed_binary_sha(&app_data_dir).await;
        tokio::task::spawn_blocking(move || {
            service::install_service(&app_data_dir, trusted_core_sha.as_deref())
        })
        .await
        .map_err(|e| t!("core.manager.installServiceTaskFailed", e = e))??;
        // The service core changed, so any cached version comparison is stale.
        self.invalidate_service_core_cache().await;
        Ok(())
    }

    /// True when an installed service runs a missing or different Mihomo core
    /// than the binary the app would launch.
    pub async fn service_core_outdated(&self) -> bool {
        let installed = tokio::task::spawn_blocking(service::is_service_installed)
            .await
            .unwrap_or(false);
        self.service_core_outdated_at(installed, &service::installed_core_path())
            .await
    }

    /// True when the installed service runs a different Mihomo version than the
    /// binary the app would launch. `mihomo -v` is cached briefly so frequent
    /// status polls do not spawn processes each time.
    async fn service_core_outdated_at(&self, service_installed: bool, service_core: &Path) -> bool {
        if !service_installed {
            return false;
        }
        // Hold the cache lock across the bounded probes so concurrent status
        // polls coalesce instead of spawning duplicate `mihomo -v` processes.
        let mut cache = self.service_core_cache.lock().await;
        if let Some((checked_at, outdated)) = *cache {
            if checked_at.elapsed() < SERVICE_CORE_CHECK_TTL {
                return outdated;
            }
        }
        let managed = self.binary_path.lock().await.clone();
        let outdated = match managed {
            None => false,
            Some(_) if !service_core.is_file() => true,
            Some(binary) => {
                let (managed_version, service_version) = tokio::join!(
                    core_updater::probe_version_tag(&binary),
                    core_updater::probe_version_tag(service_core),
                );
                match (managed_version, service_version) {
                    (Some(managed_version), Some(service_version)) => {
                        managed_version != service_version
                    }
                    // Unknown versions: `start()` reports the precise mismatch
                    // error when TUN mode actually needs the service core.
                    _ => false,
                }
            }
        };
        *cache = Some((Instant::now(), outdated));
        outdated
    }

    pub fn next_overrides_revision(&self) -> u64 {
        self.overrides_revision.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn invalidate_compose_cache(&self) {
        if let Ok(mut guard) = self.compose_cache.lock() {
            *guard = None;
        }
    }

    pub fn read_global_overrides(&self) -> OverrideFileV2 {
        match profile_store::load_global_overrides_outcome(&self.paths) {
            LoadOutcome::Ok(o) | LoadOutcome::Recovered { value: o, .. } => o,
            LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => OverrideFileV2::default(),
        }
    }

    /// Retry a deferred v1->v2 migration when the active composition becomes readable.
    /// Returns the migrated overrides when migration just completed so the caller can
    /// reload the runtime and broadcast an `overrides-updated` event.
    pub async fn try_complete_pending_migration(
        &self,
        settings: &AppSettings,
    ) -> Option<OverrideFileV2> {
        let pending = self.pending_v1_migration.lock().await.clone();
        let (v1, raw_json) = pending?;
        let topology = if settings.composition.is_empty() {
            Ok(ComposedTopology::from_base_yaml())
        } else {
            self.compose_current_cached(settings, true).and_then(|opt| {
                opt.map(|o| o.topology)
                    .ok_or_else(|| "empty topology".to_string())
            })
        };
        let Ok(topology) = topology else {
            return None;
        };
        match perform_v1_migration(&self.paths, &v1, &raw_json, &topology) {
            Ok((v2, diags)) => {
                *self.overrides.lock().await = v2.clone();
                *self.migration_report.lock().await = (!diags.is_empty()).then_some(diags);
                *self.pending_v1_migration.lock().await = None;
                Some(v2)
            }
            Err(err) => {
                eprintln!("[vanta] deferred v1 migration retry failed: {err}");
                None
            }
        }
    }

    /// Drop any deferred v1 migration once a newer v2 overrides draft is applied.
    pub async fn clear_pending_v1_migration(&self) {
        *self.pending_v1_migration.lock().await = None;
    }

    pub async fn current_info_node_filter(&self) -> InfoNodeFilter {
        let settings = self.settings.lock().await;
        InfoNodeFilter::from_settings(&settings)
    }

    pub fn compose_for_with_overrides(
        &self,
        composition: &ProfileComposition,
        yaml_overrides: &std::collections::HashMap<String, String>,
        overrides: &OverrideFileV2,
        info_node_filter: &InfoNodeFilter,
    ) -> Result<Option<ComposeOutput>, String> {
        self.compose_for_with_labels_and_overrides(
            composition,
            yaml_overrides,
            &std::collections::HashMap::new(),
            Some(overrides),
            info_node_filter,
        )
    }

    pub fn compose_for_with_labels_and_overrides(
        &self,
        composition: &ProfileComposition,
        yaml_overrides: &std::collections::HashMap<String, String>,
        label_overrides: &std::collections::HashMap<String, String>,
        overrides: Option<&OverrideFileV2>,
        info_node_filter: &InfoNodeFilter,
    ) -> Result<Option<ComposeOutput>, String> {
        let policy_names = match overrides {
            Some(overrides) => enabled_policy_names(overrides),
            None => load_enabled_policy_names(&self.paths),
        };
        compose_sources_with_mode(
            &self.paths,
            composition,
            yaml_overrides,
            label_overrides,
            false,
            &policy_names,
            crate::core::models::DEFAULT_DELAY_TEST_URL,
            info_node_filter,
        )
    }

    pub fn compose_current_cached(
        &self,
        settings: &AppSettings,
        strict_missing: bool,
    ) -> Result<Option<ComposeOutput>, String> {
        let policy_names = load_enabled_policy_names(&self.paths);
        self.compose_current_cached_with_policy_names(settings, &policy_names, strict_missing)
    }

    pub fn compose_current_with_overrides(
        &self,
        settings: &AppSettings,
        overrides: &OverrideFileV2,
        strict_missing: bool,
    ) -> Result<Option<ComposeOutput>, String> {
        let policy_names = enabled_policy_names(overrides);
        self.compose_current_cached_with_policy_names(settings, &policy_names, strict_missing)
    }

    fn compose_current_cached_with_policy_names(
        &self,
        settings: &AppSettings,
        policy_names: &std::collections::BTreeMap<String, String>,
        strict_missing: bool,
    ) -> Result<Option<ComposeOutput>, String> {
        if settings.composition.is_empty() {
            return Ok(None);
        }
        let probe_url = crate::core::models::effective_delay_test_url(settings);
        let info_node_filter = InfoNodeFilter::from_settings(settings);
        let cache_key = build_compose_cache_key(
            &self.paths,
            &settings.composition,
            policy_names,
            probe_url,
            &info_node_filter,
        );
        if let Ok(guard) = self.compose_cache.lock() {
            if let Some((cached_key, cached_output)) = guard.as_ref() {
                if *cached_key == cache_key {
                    return Ok(Some(cached_output.clone()));
                }
            }
        }
        let output = compose_sources_with_mode(
            &self.paths,
            &settings.composition,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
            strict_missing,
            policy_names,
            probe_url,
            &info_node_filter,
        )?;
        if let Some(ref value) = output {
            if let Ok(mut guard) = self.compose_cache.lock() {
                *guard = Some((cache_key, value.clone()));
            }
        }
        Ok(output)
    }

    pub async fn set_observed_mode(&self, mode: String) {
        *self.observed_mode_cache.lock().await = Some((Instant::now(), mode));
    }

    pub async fn invalidate_observed_caches(&self) {
        *self.observed_mode_cache.lock().await = None;
        self.system_proxy.lock().await.invalidate_cache();
    }

    /// Cheap session fingerprint for the background traffic collector.
    ///
    /// Returns `None` while no core session is marked as started. A changed
    /// start timestamp, controller port or secret means the collector must
    /// re-baseline instead of carrying counters across core sessions.
    pub async fn traffic_session(&self) -> Option<(u16, String, i64)> {
        let started_at = (*self.core_started_at.lock().await)?;
        let settings = self.settings.lock().await;
        Some((
            settings.controller_port,
            settings.controller_secret.clone(),
            started_at,
        ))
    }

    async fn observe_system_proxy(&self, expected_port: u16, fallback: bool) -> bool {
        if let Some(cached) = self
            .system_proxy
            .lock()
            .await
            .cached_observed(SYSPROXY_PROBE_TTL)
        {
            return cached;
        }
        let probed = tokio::task::spawn_blocking(SystemProxyManager::probe_os)
            .await
            .ok()
            .flatten();
        match probed {
            Some(obs) => {
                let active = obs.matches_vanta(expected_port);
                self.system_proxy.lock().await.record_observed(active);
                active
            }
            None => fallback,
        }
    }

    async fn observe_core_mode(
        &self,
        running: bool,
        controller_addr: &str,
        controller_secret: &str,
        fallback: &str,
    ) -> String {
        if !running {
            *self.observed_mode_cache.lock().await = None;
            return fallback.to_string();
        }
        {
            let guard = self.observed_mode_cache.lock().await;
            if let Some((ts, ref mode)) = *guard {
                if ts.elapsed() <= MODE_PROBE_TTL {
                    return mode.clone();
                }
            }
        }

        let url = format!("http://{controller_addr}/configs");
        let observed = match self
            .http_client
            .get(&url)
            .timeout(Duration::from_millis(450))
            .bearer_auth(controller_secret)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp
                .json::<serde_json::Value>()
                .await
                .ok()
                .and_then(|v| {
                    v.get("mode")
                        .and_then(|m| m.as_str())
                        .map(|s| s.to_ascii_lowercase())
                })
                .filter(|m| matches!(m.as_str(), "rule" | "global" | "direct")),
            _ => None,
        };

        if let Some(mode) = observed {
            *self.observed_mode_cache.lock().await = Some((Instant::now(), mode.clone()));
            mode
        } else {
            fallback.to_string()
        }
    }

    pub async fn status(&self) -> RuntimeStatus {
        let mut via_service = *self.running_via_service.lock().await;
        let (service_installed, service_running, service_core_running, service_version) =
            tokio::task::spawn_blocking(|| {
                let installed = service::is_service_installed();
                let (available, mihomo_up, version) = service::probe();
                (installed, available, mihomo_up, version)
            })
            .await
            .unwrap_or((false, false, false, None));
        let service_compatible = service_version
            .as_deref()
            .map(|version| version == service::SERVICE_PROTOCOL_VERSION)
            .unwrap_or(true);
        let service_core_outdated = self
            .service_core_outdated_at(service_installed, &service::installed_core_path())
            .await;

        let local_running = {
            let mut guard = self.child.lock().await;
            if let Some(child) = guard.as_mut() {
                match child.try_wait() {
                    Ok(None) => true,
                    _ => {
                        *guard = None;
                        false
                    }
                }
            } else {
                false
            }
        };

        if !via_service && !local_running && service_core_running {
            // Adopt a service core that survived an app restart so hot reload
            // uses the root-home path instead of assuming a user-mode sidecar.
            *self.running_via_service.lock().await = true;
            via_service = true;
        }
        let running = if via_service {
            if !service_core_running {
                *self.running_via_service.lock().await = false;
                if let Some(task) = self.service_log_task.lock().await.take() {
                    task.abort();
                }
            }
            service_core_running
        } else {
            local_running || service_core_running
        };

        let core_started_at = {
            let mut started_at = self.core_started_at.lock().await;
            if !running {
                *started_at = None;
            }
            *started_at
        };

        let settings = self.settings.lock().await.clone();
        let binary = self.binary_path.lock().await.clone();
        let version = self
            .core_version
            .lock()
            .await
            .clone()
            .unwrap_or_else(|| t!("core.manager.coreNotRunning"));
        let last_error = self.last_error.lock().await.clone();
        let storage_warning = render_startup_warnings(&self.startup_warnings.lock().await);
        let controller_addr = format!("127.0.0.1:{}", settings.controller_port);

        let observed_system_proxy = self
            .observe_system_proxy(settings.mixed_port, settings.system_proxy)
            .await;
        let observed_mode = self
            .observe_core_mode(
                running,
                &controller_addr,
                &settings.controller_secret,
                &settings.mode,
            )
            .await;

        RuntimeStatus {
            core_running: running,
            core_started_at,
            core_version: version,
            binary_found: binary.is_some(),
            binary_path: binary.map(|p| p.to_string_lossy().to_string()),
            observed_mode,
            desired_mode: settings.mode,
            system_proxy: observed_system_proxy,
            desired_system_proxy: settings.system_proxy,
            tun_enabled: settings.tun_enabled,
            leak_protection_enabled: settings.leak_protection_enabled,
            service_installed,
            service_running,
            service_version,
            service_compatible,
            service_core_outdated,
            tun_supported: service::is_supported(),
            mixed_port: settings.mixed_port,
            controller_addr,
            controller_secret: settings.controller_secret,
            last_error,
            storage_warning,
        }
    }

    pub async fn geodata_status(&self) -> GeodataStatus {
        let settings = self.settings.lock().await.clone();
        geodata::status(
            &self.paths.root,
            settings.geodata_auto_update,
            settings.geodata_update_interval_hours,
        )
    }

    async fn synthesize_active_config_with(
        &self,
        settings: &AppSettings,
    ) -> Result<String, String> {
        let overrides = self.overrides.lock().await.clone();
        let sources = self.sources.lock().await.clone();
        let composed = self.compose_current_with_overrides(settings, &overrides, false)?;
        merge_config_yaml_with_sources(
            composed.as_ref(),
            settings,
            &overrides,
            &sources,
            &self.paths,
        )
    }

    async fn synthesize_active_config(&self) -> Result<String, String> {
        let settings = self.settings.lock().await.clone();
        self.synthesize_active_config_with(&settings).await
    }

    /// Commit a remote-sources change (snapshots + sources.json + runtime reload)
    /// under the same lock order as `apply_overrides`, rolling back all state on failure.
    pub async fn apply_sources_file_transaction(
        &self,
        app: &AppHandle,
        expected_previous: &crate::core::sources::SourcesFile,
        new_sources: crate::core::sources::SourcesFile,
        staged_files: Vec<(PathBuf, String)>,
        deleted: Vec<(String, PathBuf)>,
        cleanup_source_ids: Vec<String>,
    ) -> Result<(), String> {
        if self.sources_read_only.load(Ordering::Acquire) {
            return Err("sources.json uses an unsupported newer version".to_string());
        }
        let _apply = self.settings_apply_lock.lock().await;
        let _state = self.state_lock.lock().await;
        let prev_sources = self.sources.lock().await.clone();
        if &prev_sources != expected_previous {
            return Err(t!("commands.remoteSourcesChanged"));
        }
        if new_sources.sources.len() > crate::core::sources::MAX_SOURCES {
            return Err("too many remote sources".to_string());
        }
        let mut ids = std::collections::HashSet::new();
        for source in &new_sources.sources {
            if !crate::core::sources::is_valid_source_id(&source.id) || !ids.insert(&source.id) {
                return Err("invalid or duplicate remote source id".to_string());
            }
        }
        let settings = self.settings.lock().await.clone();
        let overrides = self.overrides.lock().await.clone();
        let composed = self.compose_current_with_overrides(&settings, &overrides, false)?;
        let topology = composed.as_ref().map(|output| &output.topology);
        for source in new_sources.sources.iter().filter(|source| source.enabled) {
            let mut intents: Vec<String> = source
                .sets
                .iter()
                .filter(|set| set.enabled)
                .map(|set| set.intent.clone())
                .collect();
            intents.sort();
            intents.dedup();
            if intents.is_empty() {
                continue;
            }
            crate::core::sources::compile::validate_bindings_for_slots(
                topology,
                &overrides.policies,
                &source.bindings,
                &intents,
                settings.filter_info_nodes,
            )
            .map_err(|diag| {
                crate::core::sources::diagnostics::message_for(&diag.code, &diag.params)
            })?;
        }
        let prev_sources_bytes = fs::read(&self.paths.sources_file).ok();
        let prev_runtime = fs::read(&self.paths.runtime_yaml).ok();

        crate::core::sources::store::ensure_source_paths(&self.paths)?;
        if let Err(err) =
            crate::core::sources::store::commit_staged_files(&self.paths, &staged_files)
        {
            self.cleanup_new_snapshot_files(&prev_sources, &new_sources);
            for (source_id, trash) in deleted {
                let _ = crate::core::sources::store::restore_staged_delete(
                    &self.paths,
                    &source_id,
                    &trash,
                );
            }
            return Err(err);
        }
        if let Err(err) = crate::core::sources::store::save_sources(&self.paths, &new_sources) {
            self.cleanup_new_snapshot_files(&prev_sources, &new_sources);
            for (source_id, trash) in deleted {
                let _ = crate::core::sources::store::restore_staged_delete(
                    &self.paths,
                    &source_id,
                    &trash,
                );
            }
            return Err(err);
        }
        {
            let mut guard = self.sources.lock().await;
            *guard = new_sources.clone();
        }
        self.invalidate_compose_cache();
        match self.reload_or_start(app).await {
            Ok(_) => {
                for source_id in cleanup_source_ids {
                    if let Some(source) = new_sources.sources.iter().find(|s| s.id == source_id) {
                        crate::core::sources::store::cleanup_source_old_snapshots(
                            &self.paths,
                            source,
                        );
                    }
                }
                for (_, trash) in deleted {
                    let _ = fs::remove_dir_all(trash);
                }
                crate::core::sources::store::purge_trash(&self.paths);
                crate::core::sources::store::purge_staging(&self.paths);
                Ok(())
            }
            Err(err) => {
                {
                    let mut guard = self.sources.lock().await;
                    *guard = prev_sources.clone();
                }
                let mut combined = err;
                let restore_sources = match prev_sources_bytes {
                    Some(raw) => crate::core::storage::atomic_write_text(
                        &self.paths.sources_file,
                        &String::from_utf8_lossy(&raw),
                        true,
                    ),
                    None => match fs::remove_file(&self.paths.sources_file) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(error) => Err(error.to_string()),
                    },
                };
                if let Err(restore_err) = restore_sources {
                    combined = format!("{combined}; {restore_err}");
                }
                if let Some(previous) = prev_runtime {
                    if let Ok(previous) = String::from_utf8(previous) {
                        let _ = write_private_config(&self.paths.runtime_yaml, &previous);
                    }
                }
                for (source_id, trash) in deleted {
                    if let Err(restore_err) = crate::core::sources::store::restore_staged_delete(
                        &self.paths,
                        &source_id,
                        &trash,
                    ) {
                        combined = format!("{combined}; {restore_err}");
                    }
                }
                self.cleanup_new_snapshot_files(&prev_sources, &new_sources);
                if let Err(recover_err) = self.reload_or_start(app).await {
                    *self.last_error.lock().await = Some(recover_err.clone());
                    combined = format!(
                        "{combined}; {}",
                        t!("core.manager.reloadFailedAfterUpdate", err = recover_err)
                    );
                }
                Err(combined)
            }
        }
    }

    fn cleanup_new_snapshot_files(
        &self,
        previous: &crate::core::sources::SourcesFile,
        next: &crate::core::sources::SourcesFile,
    ) {
        let mut keep = std::collections::HashSet::new();
        for source in &previous.sources {
            for set in &source.sets {
                for meta in [set.snapshot.as_ref(), set.previous.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    keep.insert(meta.path.clone());
                }
            }
        }
        for source in &next.sources {
            for set in &source.sets {
                for meta in [set.snapshot.as_ref(), set.previous.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    if !keep.contains(&meta.path) {
                        let _ = fs::remove_file(self.paths.root.join(&meta.path));
                    }
                }
            }
        }
    }

    pub async fn geodata_update_due(&self, now_ms: i64) -> bool {
        let settings = self.settings.lock().await.clone();
        if !settings.geodata_auto_update {
            return false;
        }
        let interval_hours = settings.geodata_update_interval_hours;
        if interval_hours == 0 {
            return false;
        }
        // Avoid synthesizing the profile every scheduler tick: missing/stale base
        // databases or an existing stale ASN database are due without inspecting rules.
        if geodata::is_geodata_due(&self.paths.root, "", interval_hours, now_ms) {
            return true;
        }
        if self.paths.root.join(geodata::ASN_FILE).is_file() {
            return false;
        }
        let yaml = match self.synthesize_active_config_with(&settings).await {
            Ok(yaml) => yaml,
            Err(err) => {
                eprintln!("[vanta] geodata due check skipped: {err}");
                return false;
            }
        };
        geodata::references_asn(&yaml)
    }

    /// Download fresh Geo databases through the running local proxy and hot-reload the core.
    /// Manual updates include the optional ASN database so the Geo status becomes complete.
    pub async fn update_geodata(&self, app: &AppHandle) -> Result<GeodataStatus, String> {
        self.download_geodata_inner(app, GeodataUpdateMode::Manual)
            .await
    }

    /// Background refresh keeps the optional ASN database on-demand.
    pub async fn update_geodata_auto(&self, app: &AppHandle) -> Result<GeodataStatus, String> {
        self.download_geodata_inner(app, GeodataUpdateMode::Auto)
            .await
    }

    async fn prepare_and_validate_local_geodata(
        &self,
        source_path: &Path,
    ) -> Result<geodata::PreparedLocalGeodata, String> {
        let dest_dir = self.paths.root.clone();
        let source_owned = source_path.to_path_buf();
        let prepared = tokio::task::spawn_blocking(move || {
            geodata::prepare_local_geodata(&dest_dir, &source_owned)
        })
        .await
        .map_err(|e| t!("geodata.writeFileFailed", name = "geodata", e = e))??;

        let yaml = self.synthesize_active_config().await?;
        // Always make the candidate reference the imported database, otherwise
        // an unreferenced corrupt ASN/Geo file can pass `mihomo -t` untouched.
        let validation_yaml = geodata::yaml_with_forced_geodata_reference_probe(
            &yaml,
            prepared.file_name,
            prepared.geosite_probe_code.as_deref(),
        )?;
        if !self
            .validate_candidate_yaml_in_dir(prepared.validation_dir(), &validation_yaml)
            .await?
        {
            return Err(t!("core.manager.coreValidationUnavailable"));
        }
        Ok(prepared)
    }

    /// Import a local Geo database file with `.prev` backup and automatic rollback
    /// if validation or hot reload fails.
    pub async fn import_local_geodata(
        &self,
        app: &AppHandle,
        source_path: &Path,
    ) -> Result<LocalGeodataImportResult, String> {
        let _guard = self.geodata_lock.lock().await;
        let prepared = self.prepare_and_validate_local_geodata(source_path).await?;
        let file_name = prepared.file_name;

        let was_running = self.status().await.core_running;
        let swap = tokio::task::spawn_blocking(move || prepared.install())
            .await
            .map_err(|e| t!("geodata.replaceFileFailed", name = file_name, e = e))??;

        if was_running {
            if let Err(err) = self.reload_or_start(app).await {
                let mut message = t!("core.manager.reloadFailedAfterUpdate", err = err);
                let rollback_res = tokio::task::spawn_blocking(move || swap.rollback())
                    .await
                    .map_err(|e| t!("geodata.replaceFileFailed", name = file_name, e = e));
                match rollback_res {
                    Ok(Ok(())) => {}
                    Ok(Err(rollback_err)) | Err(rollback_err) => {
                        message.push_str(&format!("; {rollback_err}"));
                    }
                }
                // The failed reload fallback may have stopped the previously healthy
                // core. Restore the old database on disk, rebuild runtime.yaml from it,
                // and bring the core back before reporting the import failure.
                if let Err(recover_err) =
                    self.recover_after_geodata_rollback(app, was_running).await
                {
                    message.push_str(&format!("; {recover_err}"));
                }
                let status = self.geodata_status().await;
                let _ = app.emit("geodata-updated", &status);
                return Err(message);
            }
        }
        let commit_result = tokio::task::spawn_blocking(move || swap.commit())
            .await
            .map_err(|e| t!("geodata.replaceFileFailed", name = file_name, e = e))
            .and_then(|res| res);
        let status = self.geodata_status().await;
        let _ = app.emit("geodata-updated", &status);
        commit_result?;
        Ok(LocalGeodataImportResult {
            file_name: file_name.to_string(),
            status,
        })
    }

    async fn recover_after_geodata_rollback(
        &self,
        app: &AppHandle,
        was_running: bool,
    ) -> Result<(), String> {
        if let Err(err) = self.build_and_validate_runtime().await {
            *self.last_error.lock().await = Some(err.clone());
            return Err(err);
        }
        let status = self.status().await;
        let result = if status.core_running {
            self.reload_or_start(app).await.map(|_| ())
        } else if was_running && !self.is_user_stopped() {
            self.start_auto(app).await.map(|_| ())
        } else {
            Ok(())
        };
        if let Err(err) = result {
            *self.last_error.lock().await = Some(err.clone());
            return Err(err);
        }
        Ok(())
    }

    async fn download_geodata_inner(
        &self,
        app: &AppHandle,
        mode: GeodataUpdateMode,
    ) -> Result<GeodataStatus, String> {
        let runtime = self.status().await;
        if !runtime.core_running {
            return Err(t!("core.manager.geoDataNeedsConnectedProxy"));
        }
        let proxy_url = format!("http://127.0.0.1:{}", runtime.mixed_port);
        let yaml = self.synthesize_active_config().await?;
        let skip_if_present = matches!(mode, GeodataUpdateMode::Bootstrap);
        let include_optional_asn = matches!(mode, GeodataUpdateMode::Manual);
        let targets = geodata::download_targets(&self.paths.root, &yaml, include_optional_asn);
        // Serialize manual refreshes, post-connect bootstrap, and the background scheduler.
        let _guard = self.geodata_lock.lock().await;
        if skip_if_present && geodata::missing_geodata(&self.paths.root, &yaml).is_empty() {
            return Ok(self.geodata_status().await);
        }
        let snapshots: Vec<(String, Option<Vec<u8>>)> = targets
            .iter()
            .map(|name| (name.to_string(), fs::read(self.paths.root.join(name)).ok()))
            .collect();
        geodata::download_databases(&self.paths.root, Some(&proxy_url), &targets).await?;
        let status = self.geodata_status().await;
        let _ = app.emit("geodata-updated", &status);

        if self.status().await.core_running {
            if let Err(err) = self.reload_or_start(app).await {
                let mut message = t!("core.manager.reloadFailedAfterUpdate", err = err);
                for (name, previous) in &snapshots {
                    let target = self.paths.root.join(name);
                    let restore = match previous {
                        Some(bytes) => replace_geodata_bytes_atomic(&target, bytes),
                        None => match fs::remove_file(&target) {
                            Ok(()) => Ok(()),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                            Err(error) => Err(error.to_string()),
                        },
                    };
                    if let Err(restore_err) = restore {
                        message.push_str(&format!("; {}: {restore_err}", target.display()));
                    }
                }
                if let Err(recover_err) = self.recover_after_geodata_rollback(app, true).await {
                    message.push_str(&format!("; {recover_err}"));
                }
                let rolled_back = self.geodata_status().await;
                let _ = app.emit("geodata-updated", &rolled_back);
                return Err(message);
            }
        }

        Ok(status)
    }

    fn spawn_post_connect_geodata_bootstrap(app: &AppHandle, mixed_port: u16) {
        let Some(core) = app
            .try_state::<Arc<CoreManager>>()
            .map(|state| state.inner().clone())
        else {
            return;
        };
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let proxy_addr = format!("127.0.0.1:{mixed_port}");
            let mut ready = false;
            for _ in 0..25 {
                if core.is_user_stopped() {
                    return;
                }
                if tokio::net::TcpStream::connect(&proxy_addr).await.is_ok() {
                    ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            if !ready {
                eprintln!(
                    "[vanta] post-connect geodata download skipped: proxy {proxy_addr} not ready"
                );
                return;
            }
            if let Err(err) = core
                .download_geodata_inner(&app, GeodataUpdateMode::Bootstrap)
                .await
            {
                eprintln!("[vanta] post-connect geodata download failed: {err}");
            }
        });
    }

    pub async fn core_update_status(&self) -> CoreUpdateStatus {
        let settings = self.settings.lock().await.clone();
        let state = core_updater::load_state(&self.paths.root);
        let binary = self.effective_core_binary().await;
        let current_version = match &binary {
            Some(bin) => core_updater::probe_version_tag(bin).await,
            None => None,
        };
        let managed_path = self.paths.managed_binary_path();
        let service_core_path = service::installed_core_path();
        // Both the app-managed copy and the root-owned service copy are
        // self-updated binaries; only the bundled sidecar is not.
        let managed = binary
            .as_ref()
            .is_some_and(|path| path == &managed_path || path == &service_core_path);
        let update_available = match (&state.latest_version, &current_version) {
            (Some(latest), Some(current)) => core_updater::is_newer_version(latest, current),
            (Some(_), None) => true,
            _ => false,
        };

        CoreUpdateStatus {
            current_version,
            latest_version: state.latest_version,
            update_available,
            auto_update: settings.core_auto_update,
            update_interval_hours: settings.core_update_interval_hours,
            last_checked_at: state.last_checked_at,
            managed,
            source: core_updater::core_manifest_url(),
        }
    }

    pub async fn app_update_status(&self, app: &AppHandle) -> AppUpdateStatus {
        let settings = self.settings.lock().await.clone();
        let state = crate::core::app_updater::load_state(&self.paths.root);
        let current_version = app_version();
        let installed_version = &app.package_info().version;
        let update_available = state
            .latest_version
            .as_deref()
            .is_some_and(|latest| is_newer_app_version(latest, installed_version));
        let restart_required = self.app_update_ready_version.lock().await.is_some();

        AppUpdateStatus {
            current_version,
            latest_version: state.latest_version,
            update_available,
            auto_check: settings.app_auto_check,
            update_interval_hours: settings.app_auto_check_interval_hours,
            last_checked_at: state.last_checked_at,
            release_notes: state.release_notes,
            release_date: state.release_date,
            restart_required,
            source: crate::core::app_updater::endpoint_url(),
        }
    }

    async fn check_app_update_locked(
        &self,
        app: &AppHandle,
    ) -> Result<(AppUpdateStatus, Option<tauri_plugin_updater::Update>), String> {
        let update = crate::core::app_updater::check_for_update(app).await?;
        let installed_version = app.package_info().version.to_string();
        crate::core::app_updater::persist_check(
            &self.paths.root,
            &installed_version,
            update.as_ref(),
        )?;
        let status = self.app_update_status(app).await;
        Ok((status, update))
    }

    /// Check for a newer desktop app release and persist the result.
    pub async fn check_app_update(&self, app: &AppHandle) -> Result<AppUpdateStatus, String> {
        let _guard = self.app_update_lock.lock().await;
        let (status, _) = self.check_app_update_locked(app).await?;
        Ok(status)
    }

    /// Snapshot local config/profiles/overrides before an app or core upgrade.
    /// Best-effort: failures are logged but do not block the upgrade.
    async fn write_pre_upgrade_backup(&self, reason: &str) {
        let device_id = { self.backup.lock().await.device_id.clone() };
        let _state = self.state_lock.lock().await;
        match crate::core::snapshot::export_snapshot(&self.paths, &device_id, &app_version()) {
            Ok(payload) => {
                match crate::core::snapshot::write_pre_upgrade_backup(&self.paths, reason, &payload)
                {
                    Ok(name) => eprintln!("[vanta] pre-upgrade backup written: {name}"),
                    Err(err) => eprintln!("[vanta] pre-upgrade backup failed: {err}"),
                }
            }
            Err(err) => eprintln!("[vanta] pre-upgrade snapshot failed: {err}"),
        }
    }

    /// Download and install the latest signed desktop app update.
    ///
    /// On macOS/Linux the caller must restart the app afterwards; on Windows the
    /// updater launches the installer and exits the current process itself.
    pub async fn install_app_update(&self, app: &AppHandle) -> Result<AppUpdateStatus, String> {
        let _guard = self.app_update_lock.lock().await;
        let (_, update) = self.check_app_update_locked(app).await?;
        let Some(update) = update else {
            return Ok(self.app_update_status(app).await);
        };

        let version = update.version.clone();
        self.write_pre_upgrade_backup("app-update").await;
        let downloaded = Arc::new(AtomicU64::new(0));
        let downloaded_chunks = downloaded.clone();
        let downloaded_finished = downloaded.clone();
        let progress_app = app.clone();
        let finished_app = app.clone();
        let progress_version = version.clone();
        let finished_version = version.clone();

        update
            .download_and_install(
                move |chunk_len, content_length| {
                    let total = downloaded_chunks.fetch_add(chunk_len as u64, Ordering::Relaxed)
                        + chunk_len as u64;
                    let _ = progress_app.emit(
                        "app-update-progress",
                        AppUpdateProgress {
                            stage: "downloading".to_string(),
                            version: progress_version.clone(),
                            downloaded: total,
                            total: content_length,
                        },
                    );
                },
                move || {
                    let _ = finished_app.emit(
                        "app-update-progress",
                        AppUpdateProgress {
                            stage: "installing".to_string(),
                            version: finished_version.clone(),
                            downloaded: downloaded_finished.load(Ordering::Relaxed),
                            total: None,
                        },
                    );
                },
            )
            .await
            .map_err(|e| crate::core::app_updater::error_message(&e))?;

        *self.app_update_ready_version.lock().await = Some(version);
        Ok(self.app_update_status(app).await)
    }

    /// The binary that actually runs for the current settings: TUN mode executes the
    /// root-owned service copy, everything else the app-managed binary.
    async fn effective_core_binary(&self) -> Option<PathBuf> {
        self.effective_core_binary_at(&service::installed_core_path())
            .await
    }

    async fn effective_core_binary_at(&self, service_core: &Path) -> Option<PathBuf> {
        if self.settings.lock().await.tun_enabled && service_core.is_file() {
            return Some(service_core.to_path_buf());
        }
        self.discover_binary_if_missing().await
    }

    /// True when installing a core update also has to replace the root-owned copy the
    /// service executes, which needs an administrator prompt. Only a TUN session runs
    /// that copy; otherwise it is re-synced lazily when TUN is enabled again.
    pub async fn service_core_sync_required(&self) -> bool {
        if !self.settings.lock().await.tun_enabled {
            return false;
        }
        tokio::task::spawn_blocking(service::is_service_installed)
            .await
            .unwrap_or(false)
    }

    async fn rollback_service_core(&self) -> Result<(), String> {
        let rollback = Arc::clone(&self.service_core_rollback);
        let result = tokio::task::spawn_blocking(move || rollback())
            .await
            .map_err(|e| t!("core.manager.installServiceTaskFailed", e = e))?;
        if let Err(err) = &result {
            // The two copies are now out of sync; surface why instead of leaving a
            // bare version-mismatch error on the next TUN start.
            eprintln!("[vanta] 回滚服务内核失败: {err}");
            *self.last_error.lock().await =
                Some(t!("core.manager.serviceCoreRollbackFailed", err = err));
        }
        result
    }

    /// Promote the staged, verified binary into the root-owned service copy.
    ///
    /// Returns the message to surface on cancel or failure; `Ok(())` once the root
    /// copy holds the staged binary.
    async fn promote_service_core(
        &self,
        staging: &Path,
        expected_sha: Option<&str>,
    ) -> Result<(), String> {
        // Without the signed manifest's binary hash the copy cannot be hash-guarded
        // as root, so refuse to promote anything.
        let Some(expected_sha) = expected_sha else {
            return Err(t!("service.host.serviceCoreNotSigned"));
        };
        let promoter = Arc::clone(&self.service_core_promoter);
        let staging = staging.to_path_buf();
        let expected_sha = expected_sha.to_string();
        tokio::task::spawn_blocking(move || promoter(&staging, &expected_sha))
            .await
            .map_err(|e| t!("core.manager.installServiceTaskFailed", e = e))?
    }

    /// Discard the staged binary and, when the core was running, bring it back up.
    async fn abort_core_update(&self, app: &AppHandle, staging: &Path, was_running: bool) {
        let _ = fs::remove_file(staging);
        if was_running && !self.is_shutting_down() && !self.is_user_stopped() {
            let _ = self.start_auto(app).await;
        }
    }

    /// Undo an installed core update: restore the app-managed binary and, when it was
    /// replaced, the root-owned service copy. Returns the service rollback error.
    async fn rollback_core_update(
        &self,
        target: &Path,
        prev: Option<&Path>,
        old_bin: Option<&Path>,
        service_copy_replaced: bool,
    ) -> Result<(), String> {
        core_updater::rollback_binary(target, prev);
        *self.binary_path.lock().await = old_bin.map(Path::to_path_buf);
        let service_result = if service_copy_replaced {
            self.rollback_service_core().await
        } else {
            Ok(())
        };
        self.invalidate_service_core_cache().await;
        if let Some(old) = old_bin {
            if let Some(line) = core_updater::read_version_output(old).await {
                *self.core_version.lock().await = Some(line);
            }
        }
        service_result
    }

    fn record_release_check(&self, release: &core_updater::ReleaseInfo) -> Result<(), String> {
        let now = Utc::now().timestamp_millis();
        let mut state = core_updater::load_state(&self.paths.root);
        state.last_checked_at = now;
        state.latest_version = Some(release.tag.clone());
        core_updater::save_state(&self.paths.root, &state)
    }

    /// Refresh the "update available" state without installing anything.
    ///
    /// Used by the background scheduler when an install would need an administrator
    /// prompt (TUN mode), so the badge updates but no password dialog appears unasked.
    pub async fn check_core_update(&self) -> Result<CoreUpdateStatus, String> {
        let _guard = self.core_update_lock.lock().await;
        let release = core_updater::fetch_latest_release(&self.paths.root).await?;
        self.record_release_check(&release)?;
        Ok(self.core_update_status().await)
    }

    /// Check GitHub for a newer Mihomo release and install it.
    ///
    /// The new binary is staged and verified (`-v` + `-t`) before the running core is
    /// stopped. It is installed under the app data dir (never into the signed app
    /// bundle); when TUN mode is on the root-owned copy the service executes is
    /// replaced in the same run (one administrator prompt), so the running core is
    /// restarted with TUN still enabled. Both copies are rolled back on failure.
    pub async fn update_core(&self, app: &AppHandle) -> Result<CoreUpdateStatus, String> {
        let _guard = self.core_update_lock.lock().await;

        let old_bin = self.discover_binary_if_missing().await;
        // Compare against the version actually in use: under TUN that is the
        // root-owned service copy, not the app-managed binary.
        let current_version = match self.effective_core_binary().await {
            Some(bin) => core_updater::probe_version_tag(&bin).await,
            None => None,
        };

        let release = core_updater::fetch_latest_release(&self.paths.root).await?;
        self.record_release_check(&release)?;

        let need_update = match &current_version {
            Some(current) => core_updater::is_newer_version(&release.tag, current),
            None => true,
        };
        if !need_update {
            return Ok(self.core_update_status().await);
        }

        let bin_dir = self.paths.root.join("bin");
        fs::create_dir_all(&bin_dir).map_err(|e| t!("updater.core.createCoreDirFailed", e = e))?;
        let staging = bin_dir.join(format!(".mihomo-staging-{}", std::process::id()));
        let _ = fs::remove_file(&staging);

        if let Err(err) = core_updater::download_asset(&release, &staging).await {
            let _ = fs::remove_file(&staging);
            return Err(err);
        }
        if let Err(err) = core_updater::verify_binary(
            &staging,
            &release.tag,
            &self.paths.root,
            &self.paths.runtime_yaml,
        )
        .await
        {
            let _ = fs::remove_file(&staging);
            return Err(err);
        }

        self.write_pre_upgrade_backup("core-update").await;
        if self.is_shutting_down() {
            let _ = fs::remove_file(&staging);
            return Err(shutdown_cancelled());
        }
        let was_running = self.status().await.core_running;
        if was_running {
            self.stop().await;
        }
        if self.is_shutting_down() {
            let _ = fs::remove_file(&staging);
            return Err(shutdown_cancelled());
        }

        // Privileged copy first: if the administrator prompt is dismissed nothing on
        // disk has changed yet, so the old core can simply be started again.
        let sync_service_core = self.service_core_sync_required().await;
        if sync_service_core {
            if let Err(err) = self
                .promote_service_core(&staging, release.binary_sha256.as_deref())
                .await
            {
                self.abort_core_update(app, &staging, was_running).await;
                return Err(err);
            }
        }

        let target = self.paths.managed_binary_path();
        let prev = match core_updater::install_binary(&staging, &target) {
            Ok(prev) => prev,
            Err(err) => {
                if sync_service_core {
                    if let Err(rollback_err) = self.rollback_service_core().await {
                        self.abort_core_update(app, &staging, was_running).await;
                        return Err(format!(
                            "{err}; {}",
                            t!("core.manager.serviceCoreRollbackFailed", err = rollback_err)
                        ));
                    }
                }
                self.abort_core_update(app, &staging, was_running).await;
                return Err(err);
            }
        };
        *self.binary_path.lock().await = Some(target.clone());
        self.invalidate_service_core_cache().await;
        if let Some(line) = core_updater::read_version_output(&target).await {
            *self.core_version.lock().await = Some(line);
        }

        if was_running && !self.is_shutting_down() {
            if let Err(err) = self.start_auto(app).await {
                if self.is_shutting_down() {
                    return Err(err);
                }
                self.stop().await;
                let rollback_result = self
                    .rollback_core_update(
                        &target,
                        prev.as_deref(),
                        old_bin.as_deref(),
                        sync_service_core,
                    )
                    .await;
                if old_bin.is_some() && !self.is_user_stopped() {
                    let _ = self.start_auto(app).await;
                }
                return match rollback_result {
                    Ok(()) => Err(t!("core.manager.newCoreRolledBack", err = err)),
                    Err(rollback_err) => Err(format!(
                        "{}; {}",
                        t!("core.manager.newCoreRolledBack", err = err),
                        t!("core.manager.serviceCoreRollbackFailed", err = rollback_err)
                    )),
                };
            }
        }

        let status = self.core_update_status().await;
        let snapshot = self.status().await;
        crate::core::tray::sync_tray_menu(app, &snapshot);
        let _ = app.emit("runtime-status-changed", &snapshot);
        Ok(status)
    }

    /// Write a synthesized config to `temp_path` and validate it with `mihomo -t` when
    /// a core binary is available. Returns `Ok(false)` when only structural checks ran.
    async fn write_and_validate_synthesized(
        &self,
        synthesized: &str,
        temp_path: &Path,
        write_error: &str,
        validation_error: &str,
    ) -> Result<ValidationOutcome, String> {
        self.write_and_validate_synthesized_in_dir(
            &self.paths.root,
            synthesized,
            temp_path,
            write_error,
            validation_error,
        )
        .await
    }

    async fn write_and_validate_synthesized_in_dir(
        &self,
        home_dir: &Path,
        synthesized: &str,
        temp_path: &Path,
        write_error: &str,
        validation_error: &str,
    ) -> Result<ValidationOutcome, String> {
        // Geo databases are never bundled and are only downloaded after the proxy is
        // connected. When a profile references GEOIP/GEOSITE/IP-ASN while the databases
        // are still absent, strip only the entries backed by missing databases for a
        // bootstrap config so Mihomo can start and connect, then download via the local
        // proxy and hot-reload. Missing ASN keeps working GEOIP/GEOSITE rules intact.
        let missing = geodata::missing_geodata(home_dir, synthesized);
        let needs_geodata_bootstrap = !missing.is_empty();
        let config_to_write: std::borrow::Cow<'_, str> = if needs_geodata_bootstrap {
            std::borrow::Cow::Owned(geodata::strip_missing_geodata_references(
                synthesized,
                &missing,
            )?)
        } else {
            std::borrow::Cow::Borrowed(synthesized)
        };

        if let Err(err) = write_private_config(temp_path, config_to_write.as_ref()) {
            let _ = fs::remove_file(temp_path);
            return Err(format!("{write_error}: {err}"));
        }

        let Some(bin) = self.binary_path.lock().await.clone() else {
            return Ok(ValidationOutcome {
                validated_by_core: false,
                needs_geodata_bootstrap,
            });
        };
        let mut command = Command::new(&bin);
        command
            .arg("-t")
            .arg("-d")
            .arg(home_dir)
            .arg("-f")
            .arg(temp_path);
        // Mihomo's config validation is a short-lived, mostly serial workload.
        // Limiting its scheduler threads avoids a known Windows stall when a
        // third-party DLL suspends runtime threads during validation.
        if std::env::var_os("GOMAXPROCS").is_none() {
            command.env("GOMAXPROCS", "1");
        }
        let output = match run_bounded_validation(command, VALIDATION_TIMEOUT).await {
            Ok(output) => output,
            Err(err) => {
                let _ = fs::remove_file(temp_path);
                return Err(format!("{validation_error}: {err}"));
            }
        };

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            if geodata::is_geodata_error(&detail) {
                if let Some(hint) = geodata::missing_geodata_hint(&missing) {
                    detail.push('\n');
                    detail.push_str(&hint);
                }
            }
            let _ = fs::remove_file(temp_path);
            return Err(format!("{validation_error}: {detail}"));
        }

        Ok(ValidationOutcome {
            validated_by_core: true,
            needs_geodata_bootstrap,
        })
    }

    /// Synthesize `runtime.yaml`, validate with `mihomo -t` if binary exists, and atomically swap.
    /// Returns `Ok(true)` when geo-dependent entries were stripped for bootstrap and a
    /// post-connect proxy download should restore the full config once connected.
    pub async fn build_and_validate_runtime(&self) -> Result<bool, String> {
        let mut settings = self.settings.lock().await.clone();
        if self.tun_fallback_reason.lock().await.is_some() {
            settings.tun_enabled = false;
            settings.leak_protection_enabled = false;
        }
        self.build_and_validate_runtime_with(&settings).await
    }

    pub async fn build_and_validate_runtime_with(
        &self,
        settings: &AppSettings,
    ) -> Result<bool, String> {
        let _build_guard = self.runtime_build_lock.lock().await;
        let synthesized = self.synthesize_active_config_with(settings).await?;
        let outcome = self
            .write_and_validate_synthesized(
                &synthesized,
                &self.paths.runtime_temp_yaml,
                &t!("core.manager.writeTempConfigFailed"),
                &t!("core.manager.configValidationFailed"),
            )
            .await?;

        fs::rename(&self.paths.runtime_temp_yaml, &self.paths.runtime_yaml)
            .map_err(|e| t!("core.manager.replaceRuntimeYamlFailed", e = e))?;

        Ok(outcome.needs_geodata_bootstrap)
    }

    /// Validate a synthesized YAML string with `mihomo -t` using a temp file and clean it up.
    pub async fn validate_synthesized_yaml_with_mihomo(
        &self,
        synthesized: &str,
    ) -> Result<bool, String> {
        let temp_path = self.paths.root.join("overrides.validate.yaml");
        let result = self
            .write_and_validate_synthesized(
                synthesized,
                &temp_path,
                &t!("core.manager.writeCandidateConfigFailed"),
                &t!("core.manager.configValidationFailed"),
            )
            .await
            .map(|outcome| outcome.validated_by_core);
        let _ = fs::remove_file(&temp_path);
        result
    }

    /// Validate a standalone candidate YAML string via `mihomo -t` without
    /// mutating `runtime.yaml` or live state.
    pub async fn validate_candidate_yaml(&self, yaml: &str) -> Result<bool, String> {
        self.validate_candidate_yaml_in_dir(&self.paths.root, yaml)
            .await
    }

    pub async fn validate_candidate_yaml_in_dir(
        &self,
        home_dir: &Path,
        yaml: &str,
    ) -> Result<bool, String> {
        let temp_path = home_dir.join(format!(
            "candidate.{}.validate.yaml",
            uuid::Uuid::new_v4().simple()
        ));
        let result = self
            .write_and_validate_synthesized_in_dir(
                home_dir,
                yaml,
                &temp_path,
                &t!("core.manager.writeCandidateConfigFailed"),
                &t!("core.manager.candidateConfigInvalid"),
            )
            .await
            .map(|outcome| outcome.validated_by_core);
        let _ = fs::remove_file(&temp_path);
        result
    }

    /// Validate a hypothetical multi-profile composition without touching runtime.yaml or live state.
    pub async fn validate_remote_bindings_strict(
        &self,
        topology: Option<&ComposedTopology>,
        overrides: &OverrideFileV2,
    ) -> Result<(), String> {
        let sources = self.sources.lock().await.clone();
        let exclude_info_nodes = self.settings.lock().await.filter_info_nodes;
        for source in sources.sources.iter().filter(|source| source.enabled) {
            let mut intents: Vec<String> = source
                .sets
                .iter()
                .filter(|set| set.enabled)
                .map(|set| set.intent.clone())
                .collect();
            intents.sort();
            intents.dedup();
            if intents.is_empty() {
                continue;
            }
            crate::core::sources::compile::validate_bindings_for_slots(
                topology,
                &overrides.policies,
                &source.bindings,
                &intents,
                exclude_info_nodes,
            )
            .map_err(|diag| {
                crate::core::sources::diagnostics::message_for(&diag.code, &diag.params)
            })?;
        }
        Ok(())
    }

    pub async fn validate_candidate_composition(
        &self,
        composition: &crate::core::models::ProfileComposition,
        yaml_overrides: &std::collections::HashMap<String, String>,
        overrides: &OverrideFileV2,
    ) -> Result<bool, String> {
        self.validate_candidate_composition_with_labels(
            composition,
            yaml_overrides,
            &std::collections::HashMap::new(),
            overrides,
        )
        .await
    }

    pub async fn validate_candidate_composition_with_labels(
        &self,
        composition: &crate::core::models::ProfileComposition,
        yaml_overrides: &std::collections::HashMap<String, String>,
        label_overrides: &std::collections::HashMap<String, String>,
        overrides: &OverrideFileV2,
    ) -> Result<bool, String> {
        let settings = self.settings.lock().await.clone();
        let policy_names = enabled_policy_names(overrides);
        let composed = compose_sources_with_mode(
            &self.paths,
            composition,
            yaml_overrides,
            label_overrides,
            false,
            &policy_names,
            crate::core::models::effective_delay_test_url(&settings),
            &InfoNodeFilter::from_settings(&settings),
        )?;
        let sources = self.sources.lock().await.clone();
        let synthesized = merge_config_yaml_with_sources(
            composed.as_ref(),
            &settings,
            overrides,
            &sources,
            &self.paths,
        )?;
        let temp_path = self.paths.root.join(format!(
            "candidate.{}.validate.yaml",
            uuid::Uuid::new_v4().simple()
        ));
        let result = self
            .write_and_validate_synthesized(
                &synthesized,
                &temp_path,
                &t!("core.manager.writeCandidateConfigFailed"),
                &t!("core.manager.candidateConfigInvalid"),
            )
            .await
            .map(|outcome| outcome.validated_by_core);
        let _ = fs::remove_file(&temp_path);
        result
    }

    pub async fn remote_fetch_context(
        &self,
        mode: crate::core::models::ProfileFetchMode,
    ) -> profile_store::RemoteFetchContext {
        let status = self.status().await;
        let fake_ip_dns = if status.core_running {
            let runtime_dns = tokio::fs::read_to_string(&self.paths.runtime_yaml)
                .await
                .map(|yaml| crate::core::runtime_dns::RuntimeDnsConfig::parse(&yaml))
                .unwrap_or_default();
            if runtime_dns.enhanced_mode.as_deref() == Some("fake-ip") {
                let settings = self.settings.lock().await;
                Some(profile_store::FakeIpDnsContext {
                    controller_base: format!("http://127.0.0.1:{}", settings.controller_port),
                    controller_secret: settings.controller_secret.clone(),
                    fake_ip_range: runtime_dns.fake_ip_range,
                    fake_ip_range6: runtime_dns.fake_ip_range6,
                    ipv6: runtime_dns.ipv6,
                })
            } else {
                None
            }
        } else {
            None
        };
        profile_store::RemoteFetchContext {
            mode,
            core_running: status.core_running,
            mixed_port: status.mixed_port,
            fake_ip_dns,
        }
    }

    /// Refresh a remote profile and validate it against `active_composition` when present.
    /// Rolls back both YAML and profile metadata and notifies the frontend if validation fails.
    ///
    /// When `reload_if_active` is true, active compositions are hot-reloaded immediately
    /// under the same `state_lock` (and rolled back on reload failure).
    ///
    /// Performs the HTTP fetch **without** holding `self.state_lock`, then locks
    /// `self.state_lock` only for commit + validation + rollback.
    pub async fn refresh_remote_profile_validated(
        &self,
        app: &AppHandle,
        profile_id: &str,
        profile_name: &str,
        reload_if_active: bool,
    ) -> Result<(bool, crate::core::models::ProfileMeta), String> {
        profile_store::validate_profile_id(profile_id)?;
        let profile = profile_store::load_profiles(&self.paths)
            .into_iter()
            .find(|item| item.id == profile_id)
            .ok_or_else(|| t!("commands.profileNotFound"))?;
        let url = profile
            .url
            .clone()
            .ok_or_else(|| t!("core.profile.localProfileNoRemoteUpdate"))?;
        let fetch_ctx = self.remote_fetch_context(profile.fetch_mode).await;
        let (body, userinfo) =
            profile_store::fetch_remote_profile_legacy(&url, &profile.headers, fetch_ctx).await?;

        // Serialize with settings/composition transactions without holding the
        // settings-apply lock during network fetch.
        let _apply = self.settings_apply_lock.lock().await;
        let _state = self.state_lock.lock().await;
        // The profile may have been edited or deleted while the request was in
        // flight; never commit a stale response over newer metadata.
        let previous_snapshot = profile_store::load_profiles(&self.paths)
            .into_iter()
            .find(|item| item.id == profile_id)
            .ok_or_else(|| t!("commands.profileNotFound"))?;
        if !profile_store::same_fetch_source(&profile, &previous_snapshot) {
            return Err(t!("core.profile.changedDuringRefresh"));
        }
        let active_composition = {
            let comp = self.settings.lock().await.composition.clone();
            comp.contains(profile_id).then_some(comp)
        };
        let is_active = active_composition.is_some();
        let previous_yaml = profile_store::read_profile_yaml(&self.paths, profile_id).ok();
        let new_yaml = body.clone();
        let mut updated = profile_store::commit_refreshed_remote_profile(
            &self.paths,
            profile_id,
            body,
            userinfo,
        )?;
        self.invalidate_compose_cache();

        let validation_err = if let Some(composition) = active_composition.as_ref() {
            if reload_if_active {
                self.reload_or_start(app).await.err()
            } else {
                let overrides = self.overrides.lock().await.clone();
                match self
                    .validate_candidate_composition(
                        composition,
                        &std::collections::HashMap::new(),
                        &overrides,
                    )
                    .await
                {
                    Ok(true) => None,
                    Ok(false) => Some(t!("core.manager.coreValidationUnavailable")),
                    Err(err) => Some(err),
                }
            }
        } else {
            match self.validate_candidate_yaml(&new_yaml).await {
                Ok(true) => None,
                Ok(false) => Some(t!("core.manager.coreValidationUnavailable")),
                Err(err) => Some(err),
            }
        };

        if let Some(mut err) = validation_err {
            let yaml_restore = match previous_yaml.as_deref() {
                Some(previous) => {
                    profile_store::write_profile_yaml(&self.paths, profile_id, previous)
                }
                None => match fs::remove_file(self.paths.profile_yaml(profile_id)) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(error.to_string()),
                },
            };
            if let Err(rollback_err) = yaml_restore {
                err = format!("{err}; {rollback_err}");
            }
            if let Err(rollback_err) =
                profile_store::restore_profile_meta(&self.paths, &previous_snapshot)
            {
                err = format!("{err}; {rollback_err}");
            }
            self.invalidate_compose_cache();
            let mut recover_err = None;
            if active_composition.is_some() {
                // A failed reload fallback may have stopped the previously
                // healthy core. Rebuild from the restored files and bring it
                // back, surfacing a recovery failure instead of hiding it.
                if let Err(error) = self.reload_or_start(app).await {
                    *self.last_error.lock().await = Some(error.clone());
                    recover_err = Some(error);
                }
            }
            if !reload_if_active {
                let _ = app.emit("profile-refresh-blocked", format!("{profile_name}: {err}"));
            }
            return Err(match recover_err {
                Some(recover) => format!("{err}; {recover}"),
                None => err,
            });
        }
        if let Some(prev) = previous_yaml.as_deref() {
            if prev != new_yaml.as_str() {
                match profile_store::write_profile_backup(
                    &self.paths,
                    profile_id,
                    prev,
                    &previous_snapshot,
                ) {
                    Ok(()) => updated.has_previous_version = true,
                    Err(err) => {
                        eprintln!("[vanta] failed to save profile backup for {profile_id}: {err}");
                        updated.has_previous_version =
                            profile_store::has_profile_yaml_backup(&self.paths, profile_id);
                    }
                }
                let diff =
                    profile_store::compute_profile_diff(profile_id, profile_name, prev, &new_yaml);
                if diff.has_changes() {
                    let _ = app.emit("profile-diff", &diff);
                }
            } else {
                updated.has_previous_version =
                    profile_store::has_profile_yaml_backup(&self.paths, profile_id);
            }
        }
        Ok((is_active, updated))
    }

    /// Discover a binary when none is cached yet, invalidating the service-core
    /// comparison cache if discovery finds one.
    async fn discover_binary_if_missing(&self) -> Option<PathBuf> {
        let mut discovered = false;
        let binary = {
            let mut guard = self.binary_path.lock().await;
            if guard.is_none() {
                *guard = discover_mihomo_binary(Some(&self.paths.root));
                discovered = guard.is_some();
            }
            guard.clone()
        };
        if discovered {
            self.invalidate_service_core_cache().await;
        }
        binary
    }

    /// Make sure a usable Mihomo binary is available.
    ///
    /// Release builds ship the core as a bundle sidecar, so first launch works offline.
    /// If no bundled/updated binary is found (for example a dev build without the
    /// sidecar), fetch the latest matching GitHub release into `<appData>/bin` through
    /// the same verified updater path used for core auto-updates.
    pub async fn ensure_core_installed(&self, app: &AppHandle) -> Result<(), String> {
        if self.discover_binary_if_missing().await.is_some() {
            return Ok(());
        }
        // `update_core` restarts a running core via `start`, so box this future to
        // break the async recursion cycle (`start` → here → `update_core` → `start`).
        Box::pin(self.update_core(app)).await?;
        Ok(())
    }

    /// Explicit user-initiated start (button, menu action, TUN/update flow).
    /// Clears a previous explicit stop marker.
    pub async fn start(&self, app: &AppHandle) -> Result<RuntimeStatus, String> {
        self.user_stopped.store(false, Ordering::Release);
        self.clear_safe_mode().await;
        let tun_enabled = self.settings.lock().await.tun_enabled;
        if tun_enabled {
            self.set_tun_fallback_reason(None).await;
        }
        self.start_with_fallback(app, false).await
    }

    /// Automatic recovery/restart path. Respects `user_stopped`, including a
    /// stop that arrives while waiting for the lifecycle lock.
    pub async fn start_auto(&self, app: &AppHandle) -> Result<RuntimeStatus, String> {
        if self.is_safe_mode().await {
            return Ok(self.publish_status(app).await);
        }
        self.start_with_fallback(app, true).await
    }

    async fn start_with_fallback(
        &self,
        app: &AppHandle,
        automatic: bool,
    ) -> Result<RuntimeStatus, String> {
        *self.stable_success_due_at.lock().await = None;
        match self.start_inner(app, automatic, false).await {
            Ok(status) => {
                self.mark_stable_success_due().await;
                Ok(status)
            }
            Err(err) => {
                if self.is_shutting_down() || self.is_user_stopped() {
                    return Err(err);
                }
                let tun_enabled = self.settings.lock().await.tun_enabled;
                let fallback_none = self.tun_fallback_reason.lock().await.is_none();
                if should_attempt_auto_fallback(
                    automatic,
                    tun_enabled,
                    fallback_none,
                    self.is_shutting_down(),
                    self.is_user_stopped(),
                ) {
                    self.set_tun_fallback_reason(Some("tun-start-failed".to_string()))
                        .await;
                    if let Ok(status) = self.start_inner(app, automatic, true).await {
                        self.mark_stable_success_due().await;
                        return Ok(status);
                    }
                } else if tun_enabled && fallback_none {
                    self.set_tun_fallback_reason(Some("tun-start-failed".to_string()))
                        .await;
                }
                self.record_start_failure("core-start-failed").await;
                Err(err)
            }
        }
    }

    async fn start_inner(
        &self,
        app: &AppHandle,
        automatic: bool,
        force_non_tun: bool,
    ) -> Result<RuntimeStatus, String> {
        if automatic && self.is_user_stopped() {
            return Ok(self.publish_status(app).await);
        }
        // Never resurrect the core while the app is shutting down: a scheduler
        // tick racing the exit path would undo the graceful teardown.
        if self.is_shutting_down() {
            return Err(shutdown_cancelled());
        }
        // Refresh binary discovery in case the core was installed after launch.
        let mut bin = self.discover_binary_if_missing().await;

        if bin.is_none() {
            if let Err(err) = self.ensure_core_installed(app).await {
                let msg = t!("core.manager.coreAutoDownloadFailed", err = err);
                *self.last_error.lock().await = Some(msg.clone());
                return Err(msg);
            }
            bin = self.binary_path.lock().await.clone();
        }

        let Some(bin_path) = bin else {
            let msg = t!("core.manager.coreBinaryNotFound");
            *self.last_error.lock().await = Some(msg.clone());
            return Err(msg);
        };

        let _lifecycle = self.lifecycle_lock.lock().await;
        // An exit may have claimed the shutdown while we waited for the lock.
        if self.is_shutting_down() {
            return Err(shutdown_cancelled());
        }
        if automatic && self.is_user_stopped() {
            return Ok(self.publish_status(app).await);
        }
        let fallback_active = self.tun_fallback_reason.lock().await.is_some();
        let effective_settings = {
            let mut settings = self.settings.lock().await.clone();
            if force_non_tun || (automatic && fallback_active) {
                settings.tun_enabled = false;
                settings.leak_protection_enabled = false;
            }
            settings
        };
        let needs_geodata_bootstrap = match self
            .build_and_validate_runtime_with(&effective_settings)
            .await
        {
            Ok(needs_bootstrap) => needs_bootstrap,
            Err(err) => {
                *self.last_error.lock().await = Some(err.clone());
                return Err(err);
            }
        };
        let _ = app.emit("geodata-updated", &self.geodata_status().await);
        if automatic && self.is_user_stopped() {
            return Ok(self.publish_status(app).await);
        }
        self.stop_unlocked().await;
        self.cleanup_stale_pid();

        let (want_tun, log_retention_days, mixed_port) = (
            effective_settings.tun_enabled,
            effective_settings.log_retention_days,
            effective_settings.mixed_port,
        );
        let service_core = service::installed_core_path();
        if want_tun {
            // Refresh a stale privileged service automatically (older protocol or
            // older service core) so an app upgrade does not strand TUN users on
            // "please reinstall the service". A cancelled authorization prompt
            // falls through to the actionable errors below.
            if service::is_supported() && service::is_service_installed() {
                let (available, _, version) = tokio::task::spawn_blocking(service::probe)
                    .await
                    .unwrap_or((false, false, None));
                let core_outdated = self.service_core_outdated().await;
                if tun_service_needs_refresh(true, available, version.as_deref(), core_outdated) {
                    if let Err(err) = self.install_service_verified().await {
                        eprintln!("[vanta] automatic service refresh skipped: {err}");
                    }
                }
            }
            if !service_core.is_file() {
                let msg = t!("core.manager.serviceCoreMissing");
                *self.last_error.lock().await = Some(msg.clone());
                return Err(msg);
            }
            if let (Some(user_ver), Some(service_ver)) = (
                core_updater::probe_version_tag(&bin_path).await,
                core_updater::probe_version_tag(&service_core).await,
            ) {
                if user_ver != service_ver {
                    let msg = t!("core.manager.serviceCoreVersionMismatch");
                    *self.last_error.lock().await = Some(msg.clone());
                    return Err(msg);
                }
            }
        }

        // Detect version of the core that will actually run.
        let probe_bin = if want_tun { &service_core } else { &bin_path };
        if let Ok(out) = Command::new(probe_bin).arg("-v").output().await {
            let ver = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("Mihomo")
                .trim()
                .to_string();
            if !ver.is_empty() {
                *self.core_version.lock().await = Some(ver);
            }
        }

        if want_tun {
            let bin_for_svc = service_core;
            let dir_for_svc = self.paths.root.clone();
            let cfg_for_svc = self.paths.runtime_yaml.clone();
            // Capture the current service-log EOF before starting Mihomo. The
            // tail task waits for this baseline so startup lines are not missed.
            let (tail_ready_tx, tail_ready_rx) = tokio::sync::oneshot::channel();
            let tail_task =
                spawn_service_log_tail(app.clone(), self.logs.clone(), Some(tail_ready_tx));
            let _ = tail_ready_rx.await;
            let start_res = match tokio::task::spawn_blocking(move || {
                if !service::is_supported() {
                    return Err(t!("core.manager.tunServiceModeUnsupported"));
                }
                // A running daemon is only reusable when its protocol matches:
                // silently reusing an old/stale service skips the reinstall
                // prompt and lets it manage the core with outdated behavior.
                let (available, _, version) = service::probe();
                if !available {
                    return Err(t!("core.manager.tunRequiresServiceMode"));
                }
                if !service::protocol_compatible(available, version.as_deref()) {
                    return Err(t!("core.manager.serviceComponentOutdated"));
                }
                service::service_start_mihomo(
                    &bin_for_svc,
                    &dir_for_svc,
                    &cfg_for_svc,
                    log_retention_days,
                )
            })
            .await
            {
                Ok(result) => result,
                Err(err) => {
                    tail_task.abort();
                    return Err(t!("core.manager.serviceStartTaskFailed", err = err));
                }
            };

            match start_res {
                Ok(_) => {
                    *self.running_via_service.lock().await = true;
                    *self.core_started_at.lock().await = Some(Utc::now().timestamp_millis());
                    *self.last_error.lock().await = None;
                    *self.service_log_task.lock().await = Some(tail_task);
                    *self.tun_fallback_reason.lock().await = None;
                    if self.is_shutting_down() {
                        // An exit raced the service start: tear the core down
                        // again instead of leaving a root Mihomo orphan behind.
                        self.stop_unlocked().await;
                        return Err(shutdown_cancelled());
                    }
                    let status = self.publish_status(app).await;
                    if !status.core_running {
                        self.stop_unlocked().await;
                        let msg = t!("core.manager.coreNotRunning");
                        *self.last_error.lock().await = Some(msg.clone());
                        return Err(msg);
                    }
                    if needs_geodata_bootstrap {
                        Self::spawn_post_connect_geodata_bootstrap(app, mixed_port);
                    }
                    return Ok(status);
                }
                Err(err) => {
                    tail_task.abort();
                    *self.last_error.lock().await = Some(err.clone());
                    return Err(err);
                }
            }
        }

        let mut child = Command::new(&bin_path)
            .arg("-d")
            .arg(&self.paths.root)
            .arg("-f")
            .arg(&self.paths.runtime_yaml)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| t!("core.manager.startMihomoFailed", e = e))?;

        if let Some(pid) = child.id() {
            let _ = fs::write(&self.paths.pid_file, pid.to_string());
        }

        if let Some(stdout) = child.stdout.take() {
            let app_clone = app.clone();
            let logs = self.logs.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    publish_core_log(&app_clone, &logs, line);
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let app_clone = app.clone();
            let logs = self.logs.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    publish_core_log(&app_clone, &logs, format!("[stderr] {line}"));
                }
            });
        }

        *self.child.lock().await = Some(child);
        *self.core_started_at.lock().await = Some(Utc::now().timestamp_millis());
        *self.last_error.lock().await = None;

        // Catch a binary that crashes immediately after leaving `spawn`. The
        // privileged service performs the equivalent (longer) readiness check
        // before its command returns.
        tokio::time::sleep(Duration::from_millis(150)).await;
        {
            let mut guard = self.child.lock().await;
            if let Some(child) = guard.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    *guard = None;
                    let _ = fs::remove_file(&self.paths.pid_file);
                    let msg = t!("core.manager.startMihomoFailed", e = status);
                    *self.last_error.lock().await = Some(msg.clone());
                    return Err(msg);
                }
            }
        }
        if automatic && self.is_user_stopped() {
            self.stop_unlocked().await;
            return Ok(self.publish_status(app).await);
        }

        if self.is_shutting_down() {
            // An exit raced the spawn: terminate the child instead of leaving an
            // orphaned Mihomo holding the proxy/controller ports.
            self.stop_unlocked().await;
            return Err(shutdown_cancelled());
        }

        let status = self.publish_status(app).await;
        if needs_geodata_bootstrap {
            Self::spawn_post_connect_geodata_bootstrap(app, mixed_port);
        }
        Ok(status)
    }

    pub async fn publish_status(&self, app: &AppHandle) -> RuntimeStatus {
        let snapshot = self.status().await;
        crate::core::tray::sync_tray_menu(app, &snapshot);
        let _ = app.emit("runtime-status-changed", &snapshot);
        snapshot
    }

    pub async fn stop(&self) {
        let _lifecycle = self.lifecycle_lock.lock().await;
        self.stop_unlocked().await;
        *self.tun_fallback_reason.lock().await = None;
        *self.stable_success_due_at.lock().await = None;
        self.logs.record("info", "app", "core stopped by user");
    }

    pub async fn clear_service_runtime_state(&self) {
        let was_via_service = std::mem::replace(&mut *self.running_via_service.lock().await, false);
        if was_via_service {
            if let Some(task) = self.service_log_task.lock().await.take() {
                task.abort();
            }
            *self.core_started_at.lock().await = None;
            let _ = fs::remove_file(&self.paths.pid_file);
        }
    }

    async fn stop_managed_child(&self) {
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            terminate_child_gracefully(&mut child).await;
        }
    }

    async fn stop_unlocked(&self) {
        if let Some(task) = self.service_log_task.lock().await.take() {
            task.abort();
        }
        self.stop_managed_child().await;
        let _ = fs::remove_file(&self.paths.pid_file);

        let stopper = Arc::clone(&self.service_stopper);
        let _ = tokio::task::spawn_blocking(move || stopper()).await;
        *self.running_via_service.lock().await = false;
        *self.core_started_at.lock().await = None;
    }

    fn cleanup_stale_pid(&self) {
        let Ok(raw) = fs::read_to_string(&self.paths.pid_file) else {
            return;
        };
        if let Ok(pid) = raw.trim().parse::<u32>() {
            if pid_looks_like_mihomo(pid) {
                #[cfg(unix)]
                {
                    let _ = std::process::Command::new("kill")
                        .arg("-TERM")
                        .arg(pid.to_string())
                        .status();
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while Instant::now() < deadline && pid_looks_like_mihomo(pid) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    if pid_looks_like_mihomo(pid) {
                        let _ = std::process::Command::new("kill")
                            .arg("-KILL")
                            .arg(pid.to_string())
                            .status();
                    }
                }
                #[cfg(windows)]
                {
                    let _ = std::process::Command::new("taskkill")
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .status();
                }
            }
        }
        let _ = fs::remove_file(&self.paths.pid_file);
    }

    /// Hot-reload Mihomo via External Controller; if not running and binary exists, start it.
    pub async fn reload_or_start(&self, app: &AppHandle) -> Result<RuntimeStatus, String> {
        if self.is_shutting_down() {
            return Err(shutdown_cancelled());
        }

        enum ReloadStep {
            Finished(Result<RuntimeStatus, String>),
            StartIfStopped(RuntimeStatus),
            RestartAfterFailure {
                previous_runtime: Option<Vec<u8>>,
                via_service: bool,
            },
        }

        let lifecycle = self.lifecycle_lock.lock().await;
        let step: ReloadStep = async {
            if self.is_shutting_down() {
                return ReloadStep::Finished(Err(shutdown_cancelled()));
            }
            let previous_runtime = fs::read(&self.paths.runtime_yaml).ok();
            let needs_geodata_bootstrap = match self.build_and_validate_runtime().await {
                Ok(needs) => needs,
                Err(err) => return ReloadStep::Finished(Err(err)),
            };
            let _ = app.emit("geodata-updated", &self.geodata_status().await);

            let current = self.status().await;
            if !current.core_running {
                return ReloadStep::StartIfStopped(current);
            }

            let via_service = *self.running_via_service.lock().await;
            let reload_path = if via_service {
                let user_runtime = self.paths.runtime_yaml.clone();
                match tokio::task::spawn_blocking(move || service::sync_root_runtime(&user_runtime))
                    .await
                {
                    Ok(Ok(())) => service::root_runtime_path(),
                    Ok(Err(err)) => {
                        self.restore_previous_runtime(previous_runtime, false).await;
                        return ReloadStep::Finished(Err(err));
                    }
                    Err(err) => {
                        self.restore_previous_runtime(previous_runtime, false).await;
                        return ReloadStep::Finished(Err(t!(
                            "core.manager.serviceStartTaskFailed",
                            err = err
                        )));
                    }
                }
            } else {
                self.paths.runtime_yaml.clone()
            };

            let url = format!("http://{}/configs?force=true", current.controller_addr);
            let body = serde_json::json!({
                "path": reload_path.to_string_lossy().to_string()
            });
            let response = self
                .http_client
                .put(&url)
                .timeout(std::time::Duration::from_secs(5))
                .bearer_auth(&current.controller_secret)
                .json(&body)
                .send()
                .await;

            match response {
                Ok(r) if r.status().is_success() => {
                    let status = self.publish_status(app).await;
                    if needs_geodata_bootstrap {
                        Self::spawn_post_connect_geodata_bootstrap(app, current.mixed_port);
                    }
                    ReloadStep::Finished(Ok(status))
                }
                Ok(r) => {
                    let msg = format!(
                        "{}: HTTP {}",
                        t!("core.manager.candidateConfigInvalid"),
                        r.status()
                    );
                    self.restore_previous_runtime(previous_runtime, via_service)
                        .await;
                    *self.last_error.lock().await = Some(msg.clone());
                    ReloadStep::Finished(Err(msg))
                }
                Err(err) => {
                    if self.is_user_stopped() {
                        self.restore_previous_runtime(previous_runtime, via_service)
                            .await;
                        return ReloadStep::Finished(Ok(self.publish_status(app).await));
                    }
                    let health = self.status().await;
                    if health.core_running {
                        self.restore_previous_runtime(previous_runtime, via_service)
                            .await;
                        let msg = format!("{}: {err}", t!("core.manager.candidateConfigInvalid"));
                        *self.last_error.lock().await = Some(msg.clone());
                        return ReloadStep::Finished(Err(msg));
                    }
                    ReloadStep::RestartAfterFailure {
                        previous_runtime,
                        via_service,
                    }
                }
            }
        }
        .await;
        drop(lifecycle);

        match step {
            ReloadStep::Finished(result) => result,
            ReloadStep::StartIfStopped(current) => {
                if !self.is_user_stopped() && current.binary_found {
                    return self.start_auto(app).await;
                }
                let _ = app.emit("runtime-status-changed", &current);
                Ok(current)
            }
            ReloadStep::RestartAfterFailure {
                previous_runtime,
                via_service,
            } => {
                let result = self.start_auto(app).await;
                if result.is_err() {
                    self.restore_previous_runtime(previous_runtime, via_service)
                        .await;
                }
                result
            }
        }
    }

    async fn restore_previous_runtime(&self, previous_runtime: Option<Vec<u8>>, via_service: bool) {
        let Some(bytes) = previous_runtime else {
            return;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return;
        };
        if crate::core::storage::atomic_write_text(&self.paths.runtime_yaml, &text, true).is_err() {
            return;
        }
        if via_service {
            let user_runtime = self.paths.runtime_yaml.clone();
            let _ = tokio::task::spawn_blocking(move || service::sync_root_runtime(&user_runtime))
                .await;
        }
    }

    /// Claim the one-shot graceful shutdown transition.
    pub fn begin_shutdown(&self) -> ShutdownGate {
        match self.shutdown_state.compare_exchange(
            SHUTDOWN_IDLE,
            SHUTDOWN_RUNNING,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                *self
                    .shutdown_started_at
                    .lock()
                    .unwrap_or_else(|err| err.into_inner()) = Some(Instant::now());
                ShutdownGate::Start
            }
            Err(state) if state == SHUTDOWN_DONE => ShutdownGate::Done,
            Err(_) => repeated_exit_gate(self.shutdown_started_at(), Instant::now()),
        }
    }

    fn shutdown_started_at(&self) -> Option<Instant> {
        *self
            .shutdown_started_at
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }

    pub fn finish_shutdown(&self) {
        self.shutdown_state.store(SHUTDOWN_DONE, Ordering::Release);
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutdown_state.load(Ordering::Acquire) != SHUTDOWN_IDLE
    }

    /// Graceful teardown used by the `ExitRequested` hook and app restarts.
    ///
    /// Ordering matters for the local network environment:
    /// 1. take TUN down while Mihomo still runs so it restores routes/DNS and new
    ///    traffic immediately goes direct,
    /// 2. hand the OS system proxy back while the local endpoint is still alive,
    /// 3. close the connections Mihomo still holds so apps reconnect directly
    ///    instead of hanging on a dying socket (and are not cut a second time),
    /// 4. stop Mihomo with SIGTERM (so sing-tun can still clean up) before any
    ///    SIGKILL escalation,
    /// 5. flush the macOS resolver cache so fake-ip answers are dropped.
    pub async fn shutdown_async(&self) {
        // Bounded wait: a stuck start/stop transition must not hang the exit.
        let _lifecycle =
            tokio::time::timeout(SHUTDOWN_LIFECYCLE_TIMEOUT, self.lifecycle_lock.lock())
                .await
                .ok();

        let (controller_port, controller_secret, tun_enabled) = {
            let settings = self.settings.lock().await;
            (
                settings.controller_port,
                settings.controller_secret.clone(),
                settings.tun_enabled,
            )
        };
        let via_service = *self.running_via_service.lock().await;
        let core_present = via_service || self.child.lock().await.is_some();

        // TUN: tear down the virtual interface, routes and DNS hijack while
        // Mihomo is still alive and reachable.
        if core_present && tun_enabled && via_service {
            self.exit_disable_tun(controller_port, &controller_secret)
                .await;
        }

        self.restore_system_proxy_on_exit().await;

        if core_present {
            // End long-lived streams cleanly instead of dropping them mid-flight
            // when the proxy port disappears. New connections already bypass
            // Mihomo at this point, so they are not cut a second time.
            self.exit_close_connections(controller_port, &controller_secret)
                .await;
        }

        self.stop_core_for_exit().await;

        if tun_enabled && cfg!(target_os = "macos") {
            let _ = tokio::task::spawn_blocking(flush_macos_dns_cache).await;
        }
    }

    async fn exit_disable_tun(&self, port: u16, secret: &str) {
        self.exit_controller_request(
            reqwest::Method::PATCH,
            port,
            secret,
            "/configs",
            Some(serde_json::json!({ "tun": { "enable": false } })),
        )
        .await;
    }

    async fn exit_close_connections(&self, port: u16, secret: &str) {
        self.exit_controller_request(reqwest::Method::DELETE, port, secret, "/connections", None)
            .await;
    }

    async fn exit_controller_request(
        &self,
        method: reqwest::Method,
        port: u16,
        secret: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) {
        let url = format!("http://127.0.0.1:{port}{path}");
        let mut request = self
            .http_client
            .request(method, &url)
            .timeout(SHUTDOWN_CONTROLLER_TIMEOUT);
        if !secret.is_empty() {
            request = request.bearer_auth(secret);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let _ = request.send().await;
    }

    async fn restore_system_proxy_on_exit(&self) {
        match tokio::time::timeout(SHUTDOWN_LOCK_TIMEOUT, self.system_proxy.lock()).await {
            Ok(mut manager) => manager.restore_on_exit(),
            Err(_) => {
                // The lock is held by a stuck task; fall back to the persisted
                // ownership record so the OS proxy never points at a dead port.
                let path = owner_state_path(&self.paths.root);
                let _ = tokio::task::spawn_blocking(move || {
                    SystemProxyManager::restore_persisted_on_exit(path)
                })
                .await;
            }
        }
    }

    async fn stop_core_for_exit(&self) {
        if let Some(task) = self.service_log_task.lock().await.take() {
            task.abort();
        }
        if let Some(mut child) = self.child.lock().await.take() {
            terminate_child_gracefully(&mut child).await;
        }
        // The privileged daemon stops its core with SIGTERM + wait. Only talk to
        // it when a service is actually installed: on a fresh/sidecar-only setup
        // the socket request would just burn its timeout on exit.
        if service::is_service_installed() {
            let _ = tokio::time::timeout(
                Duration::from_secs(6),
                tokio::task::spawn_blocking(service::service_stop_mihomo),
            )
            .await;
        }
        *self.running_via_service.lock().await = false;
        *self.core_started_at.lock().await = None;
        let _ = fs::remove_file(&self.paths.pid_file);
    }

    /// Last-resort synchronous cleanup for exits that bypassed the async hook.
    /// Every step is idempotent and time-bounded; when a lock cannot be taken in
    /// time the persisted/recorded state on disk is used instead.
    pub fn shutdown_blocking(&self) {
        // Restore system proxy synchronously on exit
        if let Some(mut sp) = try_lock_with_retry(&self.system_proxy, SHUTDOWN_LOCK_TIMEOUT) {
            sp.restore_on_exit();
        } else {
            SystemProxyManager::restore_persisted_on_exit(owner_state_path(&self.paths.root));
        }
        // Kill managed mihomo child process synchronously (SIGTERM first)
        if let Some(mut guard) = try_lock_with_retry(&self.child, SHUTDOWN_LOCK_TIMEOUT) {
            if let Some(mut child) = guard.take() {
                terminate_child_blocking(&mut child);
            }
        }
        // Also catches a core spawned by a racing `start` that had not published
        // its child handle yet, or whose handle lock was unavailable. No-op once
        // the pid file is gone.
        self.terminate_recorded_pid();
        if service::is_service_installed() {
            let _ = service::service_stop_mihomo();
        }
    }

    /// Fallback used when the child handle lock is unavailable at exit: signal
    /// the PID recorded in `mihomo.pid` if it still belongs to a Mihomo process.
    fn terminate_recorded_pid(&self) {
        let pid = fs::read_to_string(&self.paths.pid_file)
            .ok()
            .and_then(|raw| raw.trim().parse::<u32>().ok())
            .filter(|pid| pid_looks_like_mihomo(*pid));
        if let Some(pid) = pid {
            #[cfg(unix)]
            {
                let _ = std::process::Command::new("kill")
                    .arg("-TERM")
                    .arg(pid.to_string())
                    .status();
                let deadline = Instant::now() + SHUTDOWN_CORE_GRACE;
                while Instant::now() < deadline && pid_looks_like_mihomo(pid) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if pid_looks_like_mihomo(pid) {
                    let _ = std::process::Command::new("kill")
                        .arg("-KILL")
                        .arg(pid.to_string())
                        .status();
                }
            }
            #[cfg(windows)]
            {
                let _ = std::process::Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .status();
            }
        }
        let _ = fs::remove_file(&self.paths.pid_file);
    }
}

/// Send SIGTERM to our child so Mihomo can close its listeners, connections and
/// TUN device. Returns false when the platform has no graceful signal path.
#[cfg(unix)]
fn signal_child_terminate(child: &Child) -> bool {
    match child.id() {
        Some(pid) => {
            // SAFETY: plain signal delivery to our own child process.
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
            true
        }
        None => false,
    }
}

#[cfg(not(unix))]
fn signal_child_terminate(_child: &Child) -> bool {
    false
}

/// Stop a managed core gracefully, escalating to SIGKILL only when it does not
/// exit within the grace window.
async fn terminate_child_gracefully(child: &mut Child) {
    if signal_child_terminate(child)
        && tokio::time::timeout(SHUTDOWN_CORE_GRACE, child.wait())
            .await
            .is_ok()
    {
        return;
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

/// Blocking variant used by the final `RunEvent::Exit` safety net.
fn terminate_child_blocking(child: &mut Child) {
    if signal_child_terminate(child) {
        let deadline = Instant::now() + SHUTDOWN_CORE_GRACE;
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = child.start_kill();
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Drop resolver entries cached while TUN `fake-ip` answers were in use, so apps
/// re-resolve through the system DNS that sing-tun restored on teardown.
#[cfg(target_os = "macos")]
fn flush_macos_dns_cache() {
    let _ = std::process::Command::new("/usr/bin/dscacheutil")
        .arg("-flushcache")
        .status();
    let _ = std::process::Command::new("/usr/bin/killall")
        .args(["-HUP", "mDNSResponder"])
        .status();
}

#[cfg(not(target_os = "macos"))]
fn flush_macos_dns_cache() {}

/// Run a configuration-check command with a hard deadline. `kill_on_drop`
/// makes dropping the timed-out output future terminate the child instead of
/// leaving an orphaned `mihomo -t` process behind.
async fn run_bounded_validation(
    mut command: Command,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = command
        .spawn()
        .map_err(|err| t!("core.manager.startValidationProcessFailed", err = err))?;
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(err)) => Err(t!("core.manager.waitValidationProcessFailed", err = err)),
        Err(_) => Err(t!(
            "core.manager.validationTimeout",
            arg0 = timeout.as_secs()
        )),
    }
}

fn publish_core_log(app: &AppHandle, logs: &LogStore, line: String) {
    let level = level_for_mihomo_line(&line);
    logs.record(level, "mihomo", &line);
    let _ = app.emit("core-log", line);
}

/// Updates warning/reopen state for a failed service-log metadata check or
/// open, returning the message to publish when it is new.
#[cfg(unix)]
fn note_service_log_error(
    err: &std::io::Error,
    warned: &mut Option<String>,
    reopen_at_end: &mut bool,
) -> Option<String> {
    if err.kind() == std::io::ErrorKind::NotFound {
        // Path briefly missing mid-rotation: the next file starts fresh.
        *warned = None;
        *reopen_at_end = false;
        return None;
    }
    // The service log lives in a root-owned directory and is created 0600;
    // surface an unreadable file once instead of failing silently forever.
    *reopen_at_end = true;
    let message = err.to_string();
    if warned.as_deref() == Some(message.as_str()) {
        return None;
    }
    *warned = Some(message.clone());
    Some(message)
}

#[cfg(unix)]
fn report_service_log_read_error(
    err: &std::io::Error,
    app: &AppHandle,
    logs: &LogStore,
    warned: &mut Option<String>,
    reopen_at_end: &mut bool,
) {
    let Some(message) = note_service_log_error(err, warned, reopen_at_end) else {
        return;
    };
    publish_core_log(
        app,
        logs,
        t!(
            "core.manager.readServiceLogFailed",
            PATH = SERVICE_LOG_PATH,
            err = message
        ),
    );
}

#[cfg(unix)]
const SERVICE_LOG_PATH: &str = "/Library/Application Support/Vanta/mihomo.log";

#[cfg(unix)]
fn spawn_service_log_tail(
    app: AppHandle,
    logs: Arc<LogStore>,
    ready: Option<tokio::sync::oneshot::Sender<()>>,
) -> tokio::task::JoinHandle<()> {
    use std::io::SeekFrom;
    use std::os::unix::fs::MetadataExt;
    use tokio::fs::File;
    use tokio::io::AsyncSeekExt;

    tokio::spawn(async move {
        let mut file: Option<File> = None;
        let mut identity: Option<(u64, u64)> = None;
        let mut pending: Vec<u8> = Vec::new();
        let mut warned_open_error: Option<String> = None;
        // Set whenever a failed open/read leaves the file position unknown; the
        // next successful open must jump to EOF instead of replaying the whole
        // retained log from offset zero.
        let mut reopen_at_end = false;

        // Attach at EOF: records written before this session are already in the
        // persistent store. If the file does not exist yet, the first open below
        // starts at offset zero so newly emitted lines are not missed.
        if let Ok(meta) = tokio::fs::metadata(SERVICE_LOG_PATH).await {
            if let Ok(mut opened) = File::open(SERVICE_LOG_PATH).await {
                if opened.seek(SeekFrom::End(0)).await.is_ok() {
                    identity = Some((meta.dev(), meta.ino()));
                    file = Some(opened);
                }
            }
        }
        if let Some(ready) = ready {
            let _ = ready.send(());
        }

        loop {
            if let Some(active) = file.as_mut() {
                if read_new_log_lines(active, &mut pending, &app, &logs)
                    .await
                    .is_err()
                {
                    file = None;
                    identity = None;
                    pending.clear();
                    reopen_at_end = true;
                }
            }

            match tokio::fs::metadata(SERVICE_LOG_PATH).await {
                Ok(meta) => {
                    let current = (meta.dev(), meta.ino());
                    if identity != Some(current) {
                        // The helper rotates by rename. Drain the old inode before
                        // switching so no final lines are lost, then start the new
                        // inode from offset zero unless recovering from a failure.
                        if let Some(old) = file.as_mut() {
                            let _ = read_new_log_lines(old, &mut pending, &app, &logs).await;
                        }
                        pending.clear();
                        match File::open(SERVICE_LOG_PATH).await {
                            Ok(mut opened) => {
                                if reopen_at_end {
                                    let _ = opened.seek(SeekFrom::End(0)).await;
                                    reopen_at_end = false;
                                }
                                identity = Some(current);
                                file = Some(opened);
                                warned_open_error = None;
                            }
                            Err(err) => {
                                file = None;
                                identity = None;
                                report_service_log_read_error(
                                    &err,
                                    &app,
                                    &logs,
                                    &mut warned_open_error,
                                    &mut reopen_at_end,
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    if let Some(old) = file.as_mut() {
                        let _ = read_new_log_lines(old, &mut pending, &app, &logs).await;
                    }
                    file = None;
                    identity = None;
                    pending.clear();
                    report_service_log_read_error(
                        &err,
                        &app,
                        &logs,
                        &mut warned_open_error,
                        &mut reopen_at_end,
                    );
                }
            }

            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
}

#[cfg(not(unix))]
fn spawn_service_log_tail(
    _app: AppHandle,
    _logs: Arc<LogStore>,
    _ready: Option<tokio::sync::oneshot::Sender<()>>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async {})
}

#[cfg(unix)]
async fn read_new_log_lines(
    file: &mut tokio::fs::File,
    pending: &mut Vec<u8>,
    app: &AppHandle,
    logs: &LogStore,
) -> std::io::Result<()> {
    use tokio::io::AsyncReadExt;

    const MAX_PENDING_BYTES: usize = 1024 * 1024;
    let mut buffer = [0u8; 8192];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        pending.extend_from_slice(&buffer[..read]);

        let mut consumed = 0;
        while let Some(relative) = pending[consumed..].iter().position(|byte| *byte == b'\n') {
            let end = consumed + relative;
            let mut line = &pending[consumed..end];
            if line.ends_with(b"\r") {
                line = &line[..line.len() - 1];
            }
            let line = String::from_utf8_lossy(line).into_owned();
            if !line.trim().is_empty() {
                publish_core_log(app, logs, line);
            }
            consumed = end + 1;
        }
        if consumed > 0 {
            pending.drain(..consumed);
        }
        // Mihomo lines are short. Avoid unbounded memory growth if a malformed
        // stream ever produces a line without a newline.
        if pending.len() > MAX_PENDING_BYTES {
            pending.clear();
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod validation_tests {
    use super::*;

    #[tokio::test]
    async fn validation_timeout_terminates_a_stalled_check() {
        let mut command = Command::new("sh");
        command.args(["-c", "exec sleep 2"]);
        let started = Instant::now();

        let error = run_bounded_validation(command, Duration::from_millis(60))
            .await
            .expect_err("a stalled validator must time out");

        assert!(error.contains("校验超时"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "timeout should not wait for the child to exit"
        );
    }

    #[tokio::test]
    async fn stop_unlocked_terminates_managed_child_via_sigterm() {
        use tokio::io::AsyncBufReadExt;
        let root = std::env::temp_dir().join(format!(
            "vanta-stop-graceful-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let mut core = CoreManager::new(paths);
        core.service_stopper = Arc::new(|| Ok(()));
        let marker = root.join("term-marker");
        let mut child = Command::new("sh")
            .args([
                "-c",
                "trap 'touch \"$1\"; exit 0' TERM; printf 'ready\\n'; while true; do sleep 0.05; done",
                "sh",
            ])
            .arg(&marker)
            .stdout(Stdio::piped())
            .spawn()
            .expect("shell should start");
        let stdout = child.stdout.take().expect("stdout should be piped");
        let mut reader = BufReader::new(stdout);
        let mut ready = String::new();
        reader.read_line(&mut ready).await.expect("readiness line");
        assert_eq!(ready.trim(), "ready");
        *core.child.lock().await = Some(child);

        core.stop_unlocked().await;

        assert!(marker.exists(), "SIGTERM handler should have run");
        assert!(core.child.lock().await.is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn validation_returns_stdout_and_status() {
        let mut command = Command::new("sh");
        command.args(["-c", "printf ok; exit 7"]);

        let output = run_bounded_validation(command, Duration::from_secs(2))
            .await
            .expect("completed validator should return output");

        assert_eq!(output.stdout, b"ok");
        assert_eq!(output.status.code(), Some(7));
    }

    #[test]
    fn shutdown_gate_is_one_shot() {
        let root = std::env::temp_dir().join(format!(
            "vanta-shutdown-gate-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let core = CoreManager::new(paths);
        assert!(!core.is_shutting_down());
        assert_eq!(core.begin_shutdown(), ShutdownGate::Start);
        assert!(core.is_shutting_down());
        assert_eq!(core.begin_shutdown(), ShutdownGate::Wait);
        core.finish_shutdown();
        assert_eq!(core.begin_shutdown(), ShutdownGate::Done);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn tun_service_refresh_only_triggers_for_stale_but_answering_daemons() {
        assert!(!tun_service_needs_refresh(
            false,
            false,
            Some(service::SERVICE_PROTOCOL_VERSION),
            false
        ));
        assert!(!tun_service_needs_refresh(true, false, None, false));
        assert!(tun_service_needs_refresh(true, true, Some("0.5.2"), false));
        assert!(tun_service_needs_refresh(
            true,
            true,
            Some(service::SERVICE_PROTOCOL_VERSION),
            true
        ));
        assert!(!tun_service_needs_refresh(
            true,
            true,
            Some(service::SERVICE_PROTOCOL_VERSION),
            false
        ));
    }

    #[tokio::test]
    async fn clear_service_runtime_state_preserves_sidecar_session_clock() {
        let root = std::env::temp_dir().join(format!(
            "vanta-service-clear-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = crate::core::paths::AppPaths::resolve(root.clone()).unwrap();
        let core = CoreManager::new(paths);
        *core.running_via_service.lock().await = true;
        *core.core_started_at.lock().await = Some(123);
        core.clear_service_runtime_state().await;
        assert!(!*core.running_via_service.lock().await);
        assert_eq!(*core.core_started_at.lock().await, None);

        *core.core_started_at.lock().await = Some(456);
        core.clear_service_runtime_state().await;
        assert_eq!(*core.core_started_at.lock().await, Some(456));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn shutdown_async_is_bounded_without_a_running_core() {
        let root = std::env::temp_dir().join(format!(
            "vanta-shutdown-noop-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let core = CoreManager::new(paths);
        let started = Instant::now();

        core.shutdown_async().await;

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "an idle shutdown must not wait on controller or service timeouts"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn repeated_exit_is_allowed_once_cleanup_wedges_past_the_grace_window() {
        let start = Instant::now();
        assert_eq!(repeated_exit_gate(None, start), ShutdownGate::Wait);
        assert_eq!(
            repeated_exit_gate(Some(start), start + Duration::from_secs(1)),
            ShutdownGate::Wait
        );
        assert_eq!(
            repeated_exit_gate(Some(start), start + SHUTDOWN_ABORT_GRACE),
            ShutdownGate::Done
        );
    }

    #[tokio::test]
    async fn graceful_terminate_prefers_sigterm_over_sigkill() {
        let mut child = Command::new("sh")
            .args(["-c", "trap 'exit 0' TERM; while true; do sleep 1; done"])
            .spawn()
            .expect("shell should start");
        let started = Instant::now();

        terminate_child_gracefully(&mut child).await;

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "SIGTERM should end the child well before the SIGKILL escalation"
        );
    }

    #[test]
    fn startup_warnings_render_in_active_language() {
        let warnings = [
            StartupWarning::OverridesRecovered,
            StartupWarning::SettingsCorrupt {
                quarantined_file: Some("settings.json.corrupt".into()),
            },
        ];
        assert!(render_startup_warnings(&[]).is_none());
        let zh = render_startup_warnings(&warnings).expect("warnings should render");
        assert!(zh.starts_with("当前订阅的覆写文件解析异常"));
        assert!(zh.contains("；"));

        let en = crate::core::i18n::with_language(crate::core::i18n::Language::EnUs, || {
            render_startup_warnings(&warnings)
        })
        .expect("warnings should render");
        assert!(en.starts_with("The active profile's overrides file failed to parse"));
        assert!(en.contains("; "));
        assert!(en.contains("(corrupt file backed up as settings.json.corrupt)"));
    }

    #[test]
    fn service_log_error_state_dedups_and_resets_on_not_found() {
        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let io = std::io::Error::other("broken");
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        let mut warned = None;
        let mut reopen_at_end = false;

        assert!(note_service_log_error(&denied, &mut warned, &mut reopen_at_end).is_some());
        assert!(reopen_at_end);
        assert!(note_service_log_error(&denied, &mut warned, &mut reopen_at_end).is_none());
        assert!(note_service_log_error(&io, &mut warned, &mut reopen_at_end).is_some());

        assert!(note_service_log_error(&missing, &mut warned, &mut reopen_at_end).is_none());
        assert!(warned.is_none());
        assert!(!reopen_at_end);
        assert!(note_service_log_error(&denied, &mut warned, &mut reopen_at_end).is_some());
    }
}

#[cfg(all(test, unix))]
mod service_core_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn write_fake_core(path: &Path, version: &str) {
        fs::write(
            path,
            format!("#!/bin/sh\necho \"Mihomo Meta {version} linux amd64\"\n"),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn temp_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vanta-manager-{name}-{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    async fn core_with_managed_binary(root: &Path, version: &str) -> CoreManager {
        let paths = AppPaths::resolve(root.to_path_buf()).unwrap();
        let core = CoreManager::new(paths);
        let managed = root.join("managed-mihomo");
        write_fake_core(&managed, version);
        *core.binary_path.lock().await = Some(managed);
        core
    }

    #[tokio::test]
    async fn service_core_outdated_caches_result_until_invalidated() {
        let root = temp_root("service-core");
        let core = core_with_managed_binary(&root, "v1.19.0").await;
        let service_core = root.join("service-mihomo");
        write_fake_core(&service_core, "v1.19.0");

        assert!(!core.service_core_outdated_at(true, &service_core).await);
        assert!(!core.service_core_outdated_at(false, &service_core).await);

        // A changed service core stays hidden by the cache until it is invalidated.
        write_fake_core(&service_core, "v1.18.0");
        assert!(!core.service_core_outdated_at(true, &service_core).await);
        core.invalidate_service_core_cache().await;
        assert!(core.service_core_outdated_at(true, &service_core).await);

        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn service_core_outdated_reports_missing_service_core() {
        let root = temp_root("service-core-missing");
        let core = core_with_managed_binary(&root, "v1.19.0").await;

        assert!(
            core.service_core_outdated_at(true, &root.join("missing"))
                .await
        );
        assert!(
            !core
                .service_core_outdated_at(false, &root.join("missing"))
                .await
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn private_runtime_writes_tighten_existing_file_permissions() {
        let root = temp_root("private-runtime");
        fs::create_dir_all(&root).unwrap();
        let runtime = root.join("runtime.yaml");
        fs::write(&runtime, "secret: old\n").unwrap();
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o644)).unwrap();

        write_private_config(&runtime, "secret: new\n").unwrap();

        let mode = fs::metadata(&runtime).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read_to_string(&runtime).unwrap(), "secret: new\n");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn effective_core_binary_tracks_tun_mode_and_service_copy() {
        let root = temp_root("effective-core");
        let core = core_with_managed_binary(&root, "v1.19.2").await;
        let managed = root.join("managed-mihomo");
        let service_core = root.join("service-mihomo");
        write_fake_core(&service_core, "v1.19.0");

        // TUN off: the app-managed binary is what runs.
        assert_eq!(
            core.effective_core_binary_at(&service_core).await,
            Some(managed.clone())
        );

        // TUN on: the root-owned service copy is what runs, even when it is older.
        core.settings.lock().await.tun_enabled = true;
        assert_eq!(
            core.effective_core_binary_at(&service_core).await,
            Some(service_core)
        );

        // TUN on without a service copy installed falls back to the managed binary.
        assert_eq!(
            core.effective_core_binary_at(&root.join("missing")).await,
            Some(managed)
        );

        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn cancelled_promotion_leaves_both_copies_untouched() {
        let root = temp_root("promote-cancel");
        let mut core = core_with_managed_binary(&root, "v1.19.0").await;
        let managed = root.join("managed-mihomo");
        let before = fs::read(&managed).unwrap();
        let staging = root.join("staged");
        write_fake_core(&staging, "v1.19.2");
        let cancelled = "promotion cancelled";
        core.service_core_promoter = Arc::new(move |_, _| Err(cancelled.to_string()));

        let err = core
            .promote_service_core(&staging, Some(&"a".repeat(64)))
            .await
            .unwrap_err();

        assert_eq!(err, cancelled);
        // The app-managed copy is only installed after the privileged step succeeds.
        assert_eq!(fs::read(&managed).unwrap(), before);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn promotion_refuses_without_a_signed_manifest_hash() {
        let root = temp_root("promote-unsigned");
        let mut core = core_with_managed_binary(&root, "v1.19.0").await;
        let staging = root.join("staged");
        write_fake_core(&staging, "v1.19.2");
        let called = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&called);
        core.service_core_promoter = Arc::new(move |_, _| {
            flag.store(true, Ordering::Relaxed);
            Ok(())
        });

        let err = core.promote_service_core(&staging, None).await.unwrap_err();

        assert_eq!(err, t!("service.host.serviceCoreNotSigned"));
        assert!(!called.load(Ordering::Relaxed));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rollback_core_update_restores_both_copies() {
        let root = temp_root("rollback");
        let mut core = core_with_managed_binary(&root, "v1.19.0").await;
        let managed = root.join("managed-mihomo");
        let staging = root.join("staged");
        write_fake_core(&staging, "v1.19.2");
        // Simulate the install that already happened: new binary in place, old as .prev.
        let prev = core_updater::install_binary(&staging, &managed).unwrap();
        assert!(prev.is_some());
        let rolled_back = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&rolled_back);
        core.service_core_rollback = Arc::new(move || {
            flag.store(true, Ordering::Relaxed);
            Ok(())
        });

        core.rollback_core_update(&managed, prev.as_deref(), Some(&managed), true)
            .await
            .unwrap();

        assert!(rolled_back.load(Ordering::Relaxed));
        assert!(fs::read_to_string(&managed).unwrap().contains("v1.19.0"));
        assert_eq!(
            *core.core_version.lock().await,
            Some("Mihomo Meta v1.19.0 linux amd64".to_string())
        );
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rollback_core_update_records_a_service_rollback_failure() {
        let root = temp_root("rollback-fail");
        let mut core = core_with_managed_binary(&root, "v1.19.0").await;
        let managed = root.join("managed-mihomo");
        let staging = root.join("staged");
        write_fake_core(&staging, "v1.19.2");
        let prev = core_updater::install_binary(&staging, &managed).unwrap();
        core.service_core_rollback = Arc::new(|| Err("authorization cancelled".to_string()));

        let err = core
            .rollback_core_update(&managed, prev.as_deref(), Some(&managed), true)
            .await
            .unwrap_err();

        assert_eq!(err, "authorization cancelled");
        // The app-managed copy is still restored; the reason is surfaced to the user.
        assert!(fs::read_to_string(&managed).unwrap().contains("v1.19.0"));
        let last_error = core.last_error.lock().await.clone().unwrap();
        assert!(
            last_error.contains("authorization cancelled"),
            "{last_error}"
        );
        let _ = fs::remove_dir_all(root);
    }

    fn minimal_geosite_bytes() -> Vec<u8> {
        let domain = b"\x08\x03\x12\x0bexample.com";
        let mut entry = vec![0x0a, 6];
        entry.extend_from_slice(b"openai");
        entry.push(0x12);
        entry.push(domain.len() as u8);
        entry.extend_from_slice(domain);
        let mut out = vec![0x0a, entry.len() as u8];
        out.extend_from_slice(&entry);
        out
    }

    #[tokio::test]
    async fn prepare_and_validate_local_geodata_fails_closed_without_touching_live_file() {
        let root = temp_root("geodata-validate-closed");
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let core = CoreManager::new(paths);
        *core.binary_path.lock().await = None;

        let live_file = root.join(geodata::GEOSITE_FILE);
        fs::write(&live_file, b"healthy-live-geosite").unwrap();
        let src = root.join("candidate.dat");
        fs::write(&src, minimal_geosite_bytes()).unwrap();

        let err = core
            .prepare_and_validate_local_geodata(&src)
            .await
            .unwrap_err();
        assert_eq!(err, t!("core.manager.coreValidationUnavailable"));
        assert_eq!(fs::read(&live_file).unwrap(), b"healthy-live-geosite");

        let failing_bin = root.join("failing-mihomo");
        fs::write(
            &failing_bin,
            "#!/bin/sh\necho \"bad geosite\" >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&failing_bin, fs::Permissions::from_mode(0o755)).unwrap();
        *core.binary_path.lock().await = Some(failing_bin);

        let err = core
            .prepare_and_validate_local_geodata(&src)
            .await
            .unwrap_err();
        assert!(err.contains("bad geosite"), "{err}");
        assert_eq!(fs::read(&live_file).unwrap(), b"healthy-live-geosite");

        let passing_bin = root.join("passing-mihomo");
        fs::write(&passing_bin, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&passing_bin, fs::Permissions::from_mode(0o755)).unwrap();
        *core.binary_path.lock().await = Some(passing_bin);

        let prepared = core.prepare_and_validate_local_geodata(&src).await.unwrap();
        assert_eq!(prepared.file_name, geodata::GEOSITE_FILE);
        assert_eq!(prepared.geosite_probe_code.as_deref(), Some("openai"));
        assert_eq!(fs::read(&live_file).unwrap(), b"healthy-live-geosite");
        let swap = prepared.install().unwrap();
        assert_eq!(fs::read(&live_file).unwrap(), minimal_geosite_bytes());
        swap.rollback().unwrap();
        assert_eq!(fs::read(&live_file).unwrap(), b"healthy-live-geosite");

        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod startup_guard_tests {
    use super::*;

    #[tokio::test]
    async fn stable_success_does_not_clear_failure_streak_when_core_is_not_running() {
        let root = std::env::temp_dir().join(format!(
            "vanta-stable-guard-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let core = CoreManager::new(paths);
        core.record_start_failure("core-start-failed").await;
        *core.stable_success_due_at.lock().await = Some(Utc::now().timestamp_millis() - 1);
        core.maybe_record_stable_success().await;
        let guard = startup_guard::load_for_paths(&core.paths);
        assert_eq!(guard.consecutive_failures, 1);
        assert!(!guard.safe_mode);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn auto_fallback_only_runs_for_automatic_starts_with_tun_intent() {
        assert!(should_attempt_auto_fallback(true, true, true, false, false));
        assert!(!should_attempt_auto_fallback(
            false, true, true, false, false
        ));
        assert!(!should_attempt_auto_fallback(
            true, false, true, false, false
        ));
        assert!(!should_attempt_auto_fallback(
            true, true, false, false, false
        ));
        assert!(!should_attempt_auto_fallback(true, true, true, true, false));
        assert!(!should_attempt_auto_fallback(true, true, true, false, true));
    }

    #[tokio::test]
    async fn clear_safe_mode_is_idempotent_and_persisted() {
        let root = std::env::temp_dir().join(format!(
            "vanta-clear-safe-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let core = CoreManager::new(paths);
        core.apply_startup_safe_mode(true).await;
        assert!(core.is_safe_mode().await);
        core.clear_safe_mode().await;
        assert!(!core.is_safe_mode().await);
        assert!(!startup_guard::load_for_paths(&core.paths).safe_mode);
        let _ = fs::remove_dir_all(root);
    }
}
