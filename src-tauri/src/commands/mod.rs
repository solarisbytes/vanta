pub mod backup;
pub mod mihomo;
pub mod remote;

use crate::core::composer::{ComposeOutput, ComposedTopology};
use crate::core::config_engine::{
    build_rule_plan_from_compiled_with_remote, build_rule_plan_from_composed_with_sources,
    compile_remote_for_composed, count_yaml_entities, merge_config_yaml_with_plan_and_sources,
};
use crate::core::logging::LogPolicy;
use crate::core::manager::CoreManager;
use crate::core::models::{
    AppMeta, AppSettings, AppSettingsView, AppUpdateStatus, ApplyOverridesResult,
    ApplyRuntimeError, CompiledPolicySummary, ComposeDiagnostics, CompositionSource,
    CompositionSourceMode, CoreUpdateStatus, GeodataStatus, GroupTargetRef, ImportPreview,
    LanAddress, LeakCheckReport, LeakProtectionStatus, LocalGeodataImportResult,
    LocalizedDiagnostic, LogExport, LogRecord, NetworkSensorStatus, NodeHealthReport,
    NodeHealthSeries, OverrideFileV2, OverridesUpdatedEvent, PendingDeepLink, PlannedRule,
    PolicyWorkspace, ProfileComposition, ProfileFetchMode, ProfileMeta, Rule, RuleSource,
    RuleTestPair, RuleTestResult, RuleWorkspace, RuntimeStatus, SettingsPatch, TrafficQuarters,
    TrafficStats, UiState, UiStatePatch,
};
use crate::core::paths::AppPaths;
use crate::core::policy;
use crate::core::policy::filter::InfoNodeFilter;
use crate::core::profile_store;
use crate::core::sources::SourcesFile;
use crate::core::traffic_stats;
use crate::core::version::app_version;
use crate::platform::{autostart, service};
use crate::t;
use chrono::Utc;
use std::fs;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

pub type SharedCore = Arc<CoreManager>;

/// Aggregated view of the effective DNS config and local leak protection
/// verdict so the settings page needs a single IPC round-trip.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtectionOverview {
    pub dns: crate::core::effective_config::EffectiveDnsConfig,
    pub protection: LeakProtectionStatus,
}

#[tauri::command]
pub async fn get_app_meta(core: State<'_, SharedCore>) -> Result<AppMeta, String> {
    let status = core.status().await;
    Ok(AppMeta {
        app_name: "Vanta".to_string(),
        version: app_version(),
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        mihomo_bundled: status.binary_found,
        mihomo_path: status.binary_path,
    })
}

#[tauri::command]
pub async fn get_runtime_status(core: State<'_, SharedCore>) -> Result<RuntimeStatus, String> {
    Ok(core.status().await)
}

#[tauri::command]
pub fn update_tray_summary(app: AppHandle, node_name: Option<String>, delay_ms: Option<u32>) {
    crate::core::tray::set_tray_summary(&app, node_name, delay_ms);
}

#[tauri::command]
pub async fn get_geodata_status(core: State<'_, SharedCore>) -> Result<GeodataStatus, String> {
    Ok(core.geodata_status().await)
}

#[tauri::command]
pub async fn run_leak_check(core: State<'_, SharedCore>) -> Result<LeakCheckReport, String> {
    crate::core::leak_check::run_leak_check(&core).await
}

#[tauri::command]
pub async fn get_network_sensor(
    core: State<'_, SharedCore>,
) -> Result<NetworkSensorStatus, String> {
    crate::core::proxy_sensor::status(&core).await
}

#[tauri::command]
pub async fn apply_cli_proxy(
    core: State<'_, SharedCore>,
    tool: String,
    host: String,
) -> Result<NetworkSensorStatus, String> {
    let mixed_port = core.settings.lock().await.mixed_port;
    let root = core.paths.root.clone();
    let home = crate::core::proxy_sensor::home_dir()?;
    let shell = crate::core::cli_proxy::ShellProfile::detect(&home);
    tokio::task::spawn_blocking(move || {
        crate::core::proxy_sensor::apply(&root, &home, &shell, &tool, &host, mixed_port)
    })
    .await
    .map_err(|err| t!("core.proxy_sensor.taskFailed", e = err))??;
    crate::core::proxy_sensor::status(&core).await
}

#[tauri::command]
pub async fn clear_cli_proxy(
    core: State<'_, SharedCore>,
    tool: String,
) -> Result<NetworkSensorStatus, String> {
    let root = core.paths.root.clone();
    let home = crate::core::proxy_sensor::home_dir()?;
    tokio::task::spawn_blocking(move || crate::core::proxy_sensor::clear(&root, &home, &tool))
        .await
        .map_err(|err| t!("core.proxy_sensor.taskFailed", e = err))??;
    crate::core::proxy_sensor::status(&core).await
}

#[tauri::command]
pub fn open_leak_test_page() -> Result<(), String> {
    let url = "https://ipleak.net/";
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();

    result
        .map(|_| ())
        .map_err(|e| t!("commands.openBrowserFailed", e = e))
}

#[tauri::command]
pub async fn get_leak_protection_status(
    core: State<'_, SharedCore>,
) -> Result<LeakProtectionStatus, String> {
    Ok(crate::core::leak_protection::status(&core).await)
}

/// Single master switch for automatic leak protection.
///
/// Enabling forces a full-tunnel TUN configuration with hardened DNS and leak guard
/// rules. Disabling turns off leak protection only and leaves TUN mode unchanged.
/// True when the privileged service answers with the protocol version this
/// app expects (a stale daemon must be reinstalled, not silently reused).
fn service_ready_blocking() -> bool {
    matches!(
        service::probe(),
        (true, _, Some(version)) if version == service::SERVICE_PROTOCOL_VERSION
    )
}

async fn privileged_service_ready() -> bool {
    tokio::task::spawn_blocking(service_ready_blocking)
        .await
        .unwrap_or(false)
}

/// Ensure the privileged service is installed, running and responsive.
/// When it is missing or stale, install/refresh it on demand (which triggers the
/// system authorization prompt) so enabling TUN / leak protection is one click.
async fn ensure_privileged_service(core: &CoreManager, feature_label: &str) -> Result<(), String> {
    if !service::is_supported() {
        return Err(t!(
            "commands.serviceModeUnsupportedFeature",
            feature_label = feature_label
        ));
    }
    // Reinstall when the service is missing/stale or still runs an older core.
    if privileged_service_ready().await && !core.service_core_outdated().await {
        return Ok(());
    }
    core.install_service_verified().await?;
    if !privileged_service_ready().await {
        return Err(t!(
            "commands.serviceModeRequiredForFeature",
            feature_label = feature_label
        ));
    }
    Ok(())
}

fn compose_active_yaml(
    core: &CoreManager,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
) -> Result<Option<crate::core::composer::ComposeOutput>, String> {
    core.compose_current_with_overrides(settings, overrides, false)
}

async fn auto_activate_if_empty(
    app: &AppHandle,
    core: &CoreManager,
    profile_id: &str,
) -> Result<(), String> {
    let previous_composition = core.settings.lock().await.composition.clone();
    let should_activate = {
        let mut guard = core.settings.lock().await;
        if guard.composition.is_empty() {
            guard.set_composition(ProfileComposition {
                sources: vec![CompositionSource {
                    profile_id: profile_id.to_string(),
                    mode: CompositionSourceMode::Full,
                    dialer_proxy: None,
                }],
            });
            profile_store::save_settings(&core.paths, &guard)?;
            true
        } else {
            false
        }
    };
    if should_activate {
        if let Err(err) = core.reload_or_start(app).await {
            {
                let mut guard = core.settings.lock().await;
                guard.composition = previous_composition;
                let _ = profile_store::save_settings(&core.paths, &guard);
            }
            let recovery_err = core.reload_or_start(app).await.err();
            return Err(match recovery_err {
                Some(recover) => format!("{err}; {recover}"),
                None => err,
            });
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn set_leak_protection(
    app: AppHandle,
    core: State<'_, SharedCore>,
    enabled: bool,
) -> Result<RuntimeStatus, String> {
    if enabled {
        ensure_privileged_service(core.inner(), &t!("commands.leakProtection")).await?;
    }
    let _apply = core.settings_apply_lock.lock().await;

    let previous = {
        let mut guard = core.settings.lock().await;
        let previous = guard.clone();
        let mut next = previous.clone();
        let changed = if enabled {
            let changed = !next.leak_protection_enabled || !next.tun_enabled;
            next.leak_protection_enabled = true;
            next.tun_enabled = true;
            changed
        } else if next.leak_protection_enabled {
            next.leak_protection_enabled = false;
            true
        } else {
            false
        };
        if !changed {
            None
        } else {
            profile_store::save_settings(&core.paths, &next)?;
            *guard = next;
            Some(previous)
        }
    };

    let Some(previous) = previous else {
        return Ok(core.status().await);
    };

    if enabled {
        core.set_tun_fallback_reason(None).await;
    }
    match core.start(&app).await {
        Ok(snapshot) => Ok(snapshot),
        Err(err) => {
            if let Err(rollback_err) = restore_settings_snapshot(core.inner(), &previous).await {
                return Err(format!("{err}; {rollback_err}"));
            }
            if let Err(restore_err) = core.start(&app).await {
                eprintln!(
                    "[vanta] failed to restore core after leak protection toggle: {restore_err}"
                );
                core.publish_status(&app).await;
            }
            if enabled {
                core.set_tun_fallback_reason(Some("tun-start-failed".to_string()))
                    .await;
            }
            Err(err)
        }
    }
}

/// Toggle strict leak protection (extra STUN/TURN port guards) while the master
/// switch is enabled. Reloads the runtime config and rolls back the setting if
/// validation or hot reload fails.
#[tauri::command]
pub async fn set_leak_protection_strict(
    app: AppHandle,
    core: State<'_, SharedCore>,
    strict: bool,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let previous = {
        let mut guard = core.settings.lock().await;
        if !guard.leak_protection_enabled {
            return Err(t!("commands.leakProtectionRequiredForStrict"));
        }
        if guard.leak_protection_strict == strict {
            None
        } else {
            let previous = guard.clone();
            let mut next = previous.clone();
            next.leak_protection_strict = strict;
            profile_store::save_settings(&core.paths, &next)?;
            *guard = next;
            Some(previous)
        }
    };

    let Some(previous) = previous else {
        return Ok(core.status().await);
    };

    match core.reload_or_start(&app).await {
        Ok(snapshot) => Ok(snapshot),
        Err(err) => {
            if let Err(rollback_err) = restore_settings_snapshot(core.inner(), &previous).await {
                return Err(format!("{err}; {rollback_err}"));
            }
            let _ = core.reload_or_start(&app).await;
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn update_geodata(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<GeodataStatus, String> {
    core.update_geodata(&app).await
}

#[tauri::command]
pub async fn get_core_update_status(
    core: State<'_, SharedCore>,
) -> Result<CoreUpdateStatus, String> {
    Ok(core.core_update_status().await)
}

#[tauri::command]
pub async fn update_core(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<CoreUpdateStatus, String> {
    let status = core.update_core(&app).await?;
    let _ = app.emit("core-update-status", &status);
    Ok(status)
}

#[tauri::command]
pub async fn get_app_update_status(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<AppUpdateStatus, String> {
    Ok(core.app_update_status(&app).await)
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<AppUpdateStatus, String> {
    let status = core.check_app_update(&app).await?;
    let _ = app.emit("app-update-status", &status);
    Ok(status)
}

#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<AppUpdateStatus, String> {
    let status = core.install_app_update(&app).await?;
    let _ = app.emit("app-update-status", &status);
    Ok(status)
}

#[tauri::command]
pub async fn restart_app(app: AppHandle, core: State<'_, SharedCore>) -> Result<(), String> {
    // Run the same graceful teardown as a normal quit before restarting: a
    // restart from the main thread skips ExitRequested/Exit entirely.
    core.shutdown_async().await;
    core.finish_shutdown();
    app.restart();
}

#[tauri::command]
pub async fn start_core(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    core.mark_user_stopped(false);
    core.clear_safe_mode().await;
    core.start(&app).await
}

#[tauri::command]
pub async fn stop_core(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    core.mark_user_stopped(true);
    core.stop().await;
    Ok(core.publish_status(&app).await)
}

#[tauri::command]
pub async fn restart_core(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    core.mark_user_stopped(false);
    core.clear_safe_mode().await;
    core.start(&app).await
}

#[tauri::command]
pub async fn clear_safe_mode(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    core.clear_safe_mode().await;
    Ok(core.publish_status(&app).await)
}

#[tauri::command]
pub async fn report_frontend_error(
    core: State<'_, SharedCore>,
    message: String,
) -> Result<(), String> {
    let truncated: String = message.chars().take(4_000).collect();
    let redacted = crate::core::logging::redact_sensitive(&truncated);
    core.logs.record("error", "ui", &redacted);
    Ok(())
}

#[tauri::command]
pub async fn get_node_health_report(
    core: State<'_, SharedCore>,
    window_hours: Option<u32>,
) -> Result<NodeHealthReport, String> {
    let root = core.paths.root.clone();
    let now = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || crate::core::node_health::report(&root, window_hours, now))
        .await
        .map_err(|e| t!("commands.getNodeHealthReportTaskFailed", e = e))?
}

#[tauri::command]
pub async fn get_node_health_samples(
    core: State<'_, SharedCore>,
    node: String,
    window_hours: Option<u32>,
    limit: Option<u32>,
) -> Result<NodeHealthSeries, String> {
    let root = core.paths.root.clone();
    let now = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        crate::core::node_health::series(&root, &node, window_hours, limit, now)
    })
    .await
    .map_err(|e| t!("commands.getNodeHealthReportTaskFailed", e = e))?
}

#[tauri::command]
pub async fn get_settings(core: State<'_, SharedCore>) -> Result<AppSettingsView, String> {
    let mut settings = core.settings.lock().await.clone();
    settings.autostart = autostart::is_autostart_enabled();
    Ok(AppSettingsView::from(&settings))
}

/// DNS fields from the same synthesized config that `runtime.yaml` will load,
/// combined with the side-effect-free leak protection verdict. Read-only and
/// intentionally excludes proxy credentials.
#[tauri::command]
pub async fn get_protection_overview(
    core: State<'_, SharedCore>,
) -> Result<ProtectionOverview, String> {
    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let sources = core.sources.lock().await.clone();
    let composed = compose_active_yaml(&core, &settings, &overrides)?;
    let dns = crate::core::effective_config::preview_with_sources(
        composed.as_ref(),
        &settings,
        &overrides,
        &sources,
        &core.paths,
    )?;
    let protection = crate::core::leak_protection::status(&core).await;
    Ok(ProtectionOverview { dns, protection })
}

async fn restore_settings_snapshot(
    core: &CoreManager,
    previous: &AppSettings,
) -> Result<(), String> {
    profile_store::save_settings(&core.paths, previous)?;
    *core.settings.lock().await = previous.clone();
    Ok(())
}

pub(crate) async fn apply_settings_patch(
    app: &AppHandle,
    core: &CoreManager,
    patch: SettingsPatch,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    apply_settings_patch_locked(app, core, patch).await
}

async fn apply_settings_patch_locked(
    app: &AppHandle,
    core: &CoreManager,
    patch: SettingsPatch,
) -> Result<RuntimeStatus, String> {
    patch.validate()?;

    let (previous, next) = {
        let mut guard = core.settings.lock().await;
        let previous = guard.clone();
        let mut candidate = previous.clone();
        candidate.apply_patch(&patch);
        // Leak protection requires the full-tunnel TUN path; turning TUN off also
        // turns the master protection off so the UI never shows a stale green switch.
        if !candidate.tun_enabled {
            candidate.leak_protection_enabled = false;
        }

        // Validate cross-field invariants before committing
        if candidate.mixed_port == candidate.controller_port {
            return Err(t!(
                "commands.proxyPortEqualsController",
                arg0 = candidate.mixed_port
            ));
        }
        profile_store::save_settings(&core.paths, &candidate)?;
        *guard = candidate.clone();
        (previous, candidate)
    };

    match apply_settings_change(app, core, &previous, &next).await {
        Ok(status) => Ok(status),
        Err(error) => {
            if let Err(rollback_err) = rollback_settings_change(app, core, &next, &previous).await {
                return Err(t!(
                    "commands.restoreSettingsFailed",
                    error = error,
                    rollback_err = rollback_err
                ));
            }
            Err(error)
        }
    }
}

#[tauri::command]
pub async fn get_effective_config(
    core: State<'_, SharedCore>,
) -> Result<crate::core::effective_config::EffectiveConfigPreview, String> {
    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let sources = core.sources.lock().await.clone();
    let composed = compose_active_yaml(&core, &settings, &overrides)?;
    crate::core::effective_config::preview_full_with_sources(
        composed.as_ref(),
        &settings,
        &overrides,
        &sources,
        &core.paths,
    )
}

#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    core: State<'_, SharedCore>,
    patch: SettingsPatch,
) -> Result<RuntimeStatus, String> {
    apply_settings_patch(&app, core.inner(), patch).await
}

async fn apply_system_proxy_transition(
    core: &CoreManager,
    previous: &AppSettings,
    next: &AppSettings,
) -> Result<(), String> {
    let prev_bypass = crate::core::models::effective_system_proxy_bypass(previous);
    let next_bypass = crate::core::models::effective_system_proxy_bypass(next);
    let endpoint_changed = previous.mixed_port != next.mixed_port || prev_bypass != next_bypass;
    // The only same-state change that needs an OS write is refreshing an active
    // proxy endpoint (e.g. mixed port or bypass list changed).
    if previous.system_proxy == next.system_proxy && (!next.system_proxy || !endpoint_changed) {
        return Ok(());
    }

    let mut manager = core.system_proxy.lock().await;
    // When turning off, `apply(false, ...)` only undoes what Vanta applied and
    // leaves proxies owned by other apps intact.
    manager.apply(next.system_proxy, next.mixed_port, &next_bypass)?;
    Ok(())
}

async fn apply_settings_change(
    app: &AppHandle,
    core: &CoreManager,
    previous: &AppSettings,
    next: &AppSettings,
) -> Result<RuntimeStatus, String> {
    let log_policy_changed = previous.log_retention_days != next.log_retention_days;
    let autostart_changed =
        previous.autostart != next.autostart || previous.silent_start != next.silent_start;
    let runtime_changed = runtime_config_changed(previous, next);

    if log_policy_changed {
        core.logs
            .reconfigure(LogPolicy::from_days(next.log_retention_days));
    }
    if autostart_changed {
        autostart::set_autostart(next.autostart, next.silent_start)?;
    }
    if previous.tray_speed != next.tray_speed {
        crate::core::tray::set_tray_speed_enabled(app, next.tray_speed);
    }
    let pinned_tray_changed = previous.pinned_tray_groups != next.pinned_tray_groups;
    apply_system_proxy_transition(core, previous, next).await?;

    core.invalidate_observed_caches().await;

    // The privileged helper reads rotation settings when it starts Mihomo.
    // In TUN mode restart only the core so the helper picks up the new policy.
    let status = if log_policy_changed && next.tun_enabled && core.status().await.core_running {
        core.start(app).await
    } else if runtime_changed {
        core.reload_or_start(app).await
    } else {
        Ok(core.publish_status(app).await)
    }?;
    if pinned_tray_changed {
        crate::core::tray::spawn_refresh_tray_proxy_groups(app);
    }
    if previous.global_shortcuts != next.global_shortcuts {
        crate::core::shortcuts::sync_shortcuts(app, &next.global_shortcuts);
    }
    Ok(status)
}

/// Restore the last known-good settings after a failed apply. The persisted
/// file is restored first, then side effects, then the running core. This
/// keeps UI, disk and kernel consistent even when validation/restart fails.
async fn rollback_settings_change(
    app: &AppHandle,
    core: &CoreManager,
    failed: &AppSettings,
    previous: &AppSettings,
) -> Result<(), String> {
    let mut first_error: Option<String> = None;
    {
        let mut guard = core.settings.lock().await;
        *guard = previous.clone();
        if let Err(error) = profile_store::save_settings(&core.paths, &guard) {
            first_error = Some(t!("commands.savePreviousSettingsFailed", error = error));
        }
    }

    let log_policy_changed = failed.log_retention_days != previous.log_retention_days;
    if log_policy_changed {
        core.logs
            .reconfigure(LogPolicy::from_days(previous.log_retention_days));
    }
    if failed.autostart != previous.autostart || failed.silent_start != previous.silent_start {
        if let Err(error) = autostart::set_autostart(previous.autostart, previous.silent_start) {
            if first_error.is_none() {
                first_error = Some(t!("commands.restoreAutostartFailed", error = error));
            }
        }
    }
    if failed.tray_speed != previous.tray_speed {
        crate::core::tray::set_tray_speed_enabled(app, previous.tray_speed);
    }
    if failed.global_shortcuts != previous.global_shortcuts {
        crate::core::shortcuts::sync_shortcuts(app, &previous.global_shortcuts);
    }
    if let Err(error) = apply_system_proxy_transition(core, failed, previous).await {
        if first_error.is_none() {
            first_error = Some(t!("commands.restoreSystemProxyError", error = error));
        }
    }
    core.invalidate_observed_caches().await;

    if runtime_config_changed(failed, previous) || (log_policy_changed && previous.tun_enabled) {
        if let Err(error) = core.reload_or_start(app).await {
            if first_error.is_none() {
                first_error = Some(t!("commands.restoreCoreStateFailed", error = error));
            }
        }
    }
    core.publish_status(app).await;

    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[tauri::command]
pub async fn get_ui_state(core: State<'_, SharedCore>) -> Result<UiState, String> {
    Ok(core.ui_state.lock().await.clone())
}

#[tauri::command]
pub async fn patch_ui_state(
    app: AppHandle,
    core: State<'_, SharedCore>,
    patch: UiStatePatch,
) -> Result<UiState, String> {
    let language_changed = patch.language.is_some();
    let next = {
        let mut guard = core.ui_state.lock().await;
        guard.apply_patch(&patch);
        let snapshot = guard.clone();
        if let Err(err) = profile_store::save_ui_state(&core.paths, &snapshot) {
            eprintln!("[vanta] failed to persist ui-state.json: {err}");
        }
        snapshot
    };
    if language_changed {
        crate::core::tray::update_tray_language(&app, &next.language).await;
    }
    Ok(next)
}

fn runtime_config_changed(previous: &AppSettings, next: &AppSettings) -> bool {
    previous.mixed_port != next.mixed_port
        || previous.allow_lan != next.allow_lan
        || previous.ipv6 != next.ipv6
        || previous.mode != next.mode
        || previous.tun_enabled != next.tun_enabled
        || previous.leak_protection_enabled != next.leak_protection_enabled
        || previous.leak_protection_strict != next.leak_protection_strict
        || previous.controller_port != next.controller_port
        || previous.controller_secret != next.controller_secret
        || previous.bypass_list != next.bypass_list
        || previous.active_profile_id != next.active_profile_id
        || previous.composition != next.composition
        || previous.tun_dns_policy != next.tun_dns_policy
        || previous.tun_dns_nameservers != next.tun_dns_nameservers
        || previous.tun_stack != next.tun_stack
        || previous.tun_strict_route != next.tun_strict_route
        || previous.bypass_entries != next.bypass_entries
        || previous.filter_info_nodes != next.filter_info_nodes
        || (next.filter_info_nodes && previous.info_node_blocklist != next.info_node_blocklist)
        || previous.delay_test_url != next.delay_test_url
        || previous.core_log_level != next.core_log_level
        || previous.find_process_mode != next.find_process_mode
}

pub(crate) async fn set_proxy_mode_inner(
    app: &AppHandle,
    core: &CoreManager,
    mode: &str,
) -> Result<RuntimeStatus, String> {
    if !matches!(mode, "rule" | "global" | "direct") {
        return Err(t!("commands.unsupportedProxyMode", mode = mode));
    }
    let _apply = core.settings_apply_lock.lock().await;
    set_proxy_mode_locked(app, core, mode).await
}

async fn set_proxy_mode_locked(
    app: &AppHandle,
    core: &CoreManager,
    mode: &str,
) -> Result<RuntimeStatus, String> {
    let previous_mode = core.settings.lock().await.mode.clone();
    let st = persist_proxy_mode(core, mode).await?;

    if st.core_running {
        let url = format!("http://{}/configs", st.controller_addr);
        let response = core
            .http_client
            .patch(&url)
            .timeout(std::time::Duration::from_secs(5))
            .bearer_auth(&st.controller_secret)
            .json(&serde_json::json!({ "mode": mode }))
            .send()
            .await;
        let patch_err = match response {
            Ok(r) if r.status().is_success() => {
                core.set_observed_mode(mode.to_string()).await;
                None
            }
            Ok(r) => Some(t!("commands.switchProxyModeHttpError", arg0 = r.status())),
            Err(err) => Some(t!("commands.switchProxyModeFailed", err = err)),
        };
        if let Some(err_msg) = patch_err {
            if let Err(rollback_err) = restore_proxy_mode(core, &previous_mode).await {
                eprintln!("[vanta] failed to restore proxy mode after PATCH error: {rollback_err}");
            }
            core.invalidate_observed_caches().await;
            core.publish_status(app).await;
            return Err(err_msg);
        }
    }

    Ok(core.publish_status(app).await)
}

/// Atomic mode cycle used by the global shortcut. Serialising the read and
/// write under the settings apply lock prevents two quick presses from both
/// computing the same "next" mode and losing one transition.
pub(crate) async fn cycle_proxy_mode_inner(
    app: &AppHandle,
    core: &CoreManager,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let current = core.settings.lock().await.mode.clone();
    let next = match current.as_str() {
        "rule" => "global",
        "global" => "direct",
        _ => "rule",
    };
    set_proxy_mode_locked(app, core, next).await
}

#[tauri::command]
pub async fn set_proxy_mode(
    app: AppHandle,
    core: State<'_, SharedCore>,
    mode: String,
) -> Result<RuntimeStatus, String> {
    set_proxy_mode_inner(&app, core.inner(), &mode).await
}

/// Re-check runtime side effects after sleep/wake or window resume.
/// Recovers a crashed TUN service core when not explicitly stopped, and
/// refreshes observed OS proxy state without overwriting user/external changes.
#[tauri::command]
pub async fn reconcile_runtime(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    core.invalidate_observed_caches().await;
    let settings = core.settings.lock().await.clone();
    let status = core.status().await;
    // Recover a TUN service core that died while the app was hidden/asleep,
    // but never fight an explicit user stop.
    if !status.core_running
        && settings.tun_enabled
        && !core.is_user_stopped()
        && status.service_installed
    {
        let _ = core.start_auto(&app).await;
    }
    Ok(core.publish_status(&app).await)
}

async fn restore_proxy_mode(core: &CoreManager, previous_mode: &str) -> Result<(), String> {
    let mut guard = core.settings.lock().await;
    guard.mode = previous_mode.to_string();
    profile_store::save_settings(&core.paths, &guard)
}

async fn persist_proxy_mode(core: &CoreManager, mode: &str) -> Result<RuntimeStatus, String> {
    {
        let mut guard = core.settings.lock().await;
        guard.mode = mode.to_string();
        profile_store::save_settings(&core.paths, &guard)?;
    }
    // `status()` also locks settings. Await it only after releasing the guard above,
    // otherwise the command waits on itself and every later settings reader hangs.
    Ok(core.status().await)
}

/// Apply an explicit system-proxy on/off request (settings switch, tray,
/// command palette).
///
/// When the saved intent already matches the request we still re-apply the OS
/// proxy. An identical settings patch would otherwise be a silent no-op, so a
/// user could not recover after the OS proxy drifted away (another app changed
/// it, a previous apply failed, ...). The UI always shows the observed state,
/// which means toggling the switch again has to be a real retry.
pub(crate) async fn set_system_proxy_inner(
    app: &AppHandle,
    core: &CoreManager,
    enabled: bool,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let already_desired = core.settings.lock().await.system_proxy == enabled;
    if !already_desired {
        let patch = SettingsPatch {
            system_proxy: Some(enabled),
            ..SettingsPatch::default()
        };
        return apply_settings_patch_locked(app, core, patch).await;
    }

    let settings = core.settings.lock().await.clone();
    let bypass = crate::core::models::effective_system_proxy_bypass(&settings);
    core.system_proxy
        .lock()
        .await
        .apply(enabled, settings.mixed_port, &bypass)?;
    // `apply` remembers the state it asked for; drop the cache so the next
    // status read verifies the real OS state instead.
    core.invalidate_observed_caches().await;
    Ok(core.publish_status(app).await)
}

#[tauri::command]
pub async fn set_system_proxy(
    app: AppHandle,
    core: State<'_, SharedCore>,
    enabled: bool,
) -> Result<RuntimeStatus, String> {
    set_system_proxy_inner(&app, core.inner(), enabled).await
}

pub(crate) async fn set_tun_enabled_inner(
    app: &AppHandle,
    core: &CoreManager,
    enabled: bool,
) -> Result<RuntimeStatus, String> {
    if enabled {
        ensure_privileged_service(core, &t!("common.tunInterface")).await?;
    }
    let _apply = core.settings_apply_lock.lock().await;

    let previous_settings = {
        let mut guard = core.settings.lock().await;
        let previous = guard.clone();
        let mut next = previous.clone();
        next.tun_enabled = enabled;
        if !enabled {
            // Plain TUN off also exits automatic leak protection.
            next.leak_protection_enabled = false;
        }
        profile_store::save_settings(&core.paths, &next)?;
        *guard = next;
        previous
    };

    core.set_tun_fallback_reason(None).await;
    // Switching between user-mode sidecar and root service-mode requires a clean restart
    match core.start(app).await {
        Ok(snapshot) => Ok(snapshot),
        Err(err) => {
            if let Err(rollback_err) = restore_settings_snapshot(core, &previous_settings).await {
                return Err(format!("{err}; {rollback_err}"));
            }
            // A failed start may already have stopped the previous sidecar.
            // Re-apply the last good settings so a rejected TUN toggle cannot
            // leave the user with no core and an unchanged UI.
            if let Err(restore_err) = core.start(app).await {
                eprintln!("[vanta] failed to restore core after TUN toggle: {restore_err}");
                core.publish_status(app).await;
            }
            if enabled {
                core.set_tun_fallback_reason(Some("tun-start-failed".to_string()))
                    .await;
            }
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn set_tun_enabled(
    app: AppHandle,
    core: State<'_, SharedCore>,
    enabled: bool,
) -> Result<RuntimeStatus, String> {
    set_tun_enabled_inner(&app, core.inner(), enabled).await
}

#[tauri::command]
pub async fn install_service(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    core.inner().install_service_verified().await?;
    Ok(core.publish_status(&app).await)
}

#[tauri::command]
pub async fn uninstall_service(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    // Run the privileged removal first so cancelling the authorization prompt
    // leaves settings, the installed service, and the running core untouched.
    tokio::task::spawn_blocking(service::uninstall_service)
        .await
        .map_err(|e| t!("commands.uninstallServiceTaskFailed", e = e))??;

    let was_tun = {
        let guard = core.settings.lock().await;
        guard.tun_enabled || guard.leak_protection_enabled
    };
    if was_tun {
        let mut next_settings = { core.settings.lock().await.clone() };
        next_settings.tun_enabled = false;
        next_settings.leak_protection_enabled = false;
        profile_store::save_settings(&core.paths, &next_settings)?;
        *core.settings.lock().await = next_settings;
        core.stop().await;
    }
    core.clear_service_runtime_state().await;
    core.invalidate_service_core_cache().await;

    let st = core.status().await;
    if st.binary_found && was_tun {
        return core.start(&app).await;
    }

    crate::core::tray::sync_tray_menu(&app, &st);
    let _ = app.emit("runtime-status-changed", &st);
    Ok(st)
}

fn redact_profile_url_for_list(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    let port = parsed
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Some(format!("{}://{host}{port}", parsed.scheme()))
}

/// Strip subscription tokens and custom auth headers from profile metadata sent
/// to the list UI. The edit dialog fetches the full metadata only on demand.
fn redact_profile_meta(mut meta: ProfileMeta) -> ProfileMeta {
    meta.url = meta.url.as_deref().and_then(redact_profile_url_for_list);
    meta.headers.clear();
    meta
}

#[tauri::command]
pub async fn list_profiles(core: State<'_, SharedCore>) -> Result<Vec<ProfileMeta>, String> {
    Ok(profile_store::load_profiles(&core.paths)
        .into_iter()
        .map(redact_profile_meta)
        .collect())
}

#[tauri::command]
pub async fn get_profile_edit_meta(
    core: State<'_, SharedCore>,
    id: String,
) -> Result<ProfileMeta, String> {
    profile_store::validate_profile_id(&id)?;
    profile_store::load_profiles(&core.paths)
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))
}

async fn inspect_import_source(
    slot: &crate::core::import::PendingNodeImportSlot,
    source: crate::core::import::ImportSource,
) -> Result<ImportPreview, String> {
    // Parsing up to 16 MB of YAML/Base64 is CPU-bound; keep it off the async
    // worker so other IPC/tray tasks are not stalled.
    let (preview, pending_node_raw) = tokio::task::spawn_blocking(move || {
        crate::core::import::inspect_import_source_with_pending(source)
    })
    .await
    .map_err(|e| t!("core.import.readFileFailed", e = e))?;
    Ok(crate::core::import::attach_import_token(
        preview,
        pending_node_raw,
        slot,
    ))
}

fn claim_import_input(
    import_token: Option<&str>,
    slot: &crate::core::import::PendingNodeImportSlot,
    fallback: Option<String>,
) -> Result<(String, Option<crate::core::import::PendingImportClaim>), String> {
    if let Some(token) = import_token
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        let claim = slot
            .claim_guard(token)
            .ok_or_else(|| t!("core.import.pendingNodeImportExpired"))?;
        return Ok((claim.input().to_string(), Some(claim)));
    }
    fallback
        .filter(|value| !value.trim().is_empty())
        .map(|value| (value, None))
        .ok_or_else(|| t!("core.import.pendingNodeImportExpired"))
}

#[tauri::command]
pub async fn inspect_import_input(
    slot: State<'_, crate::core::import::PendingNodeImportSlot>,
    text: String,
) -> Result<ImportPreview, String> {
    inspect_import_source(&slot, crate::core::import::ImportSource::Text(text)).await
}

#[tauri::command]
pub async fn inspect_import_file(
    slot: State<'_, crate::core::import::PendingNodeImportSlot>,
    path: String,
) -> Result<ImportPreview, String> {
    inspect_import_source(
        &slot,
        crate::core::import::ImportSource::Path(std::path::PathBuf::from(path)),
    )
    .await
}

#[tauri::command]
pub fn take_pending_deep_link(
    slot: State<'_, crate::core::import::PendingDeepLinkSlot>,
) -> Option<PendingDeepLink> {
    slot.take()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn import_profile_url(
    app: AppHandle,
    core: State<'_, SharedCore>,
    slot: State<'_, crate::core::import::PendingNodeImportSlot>,
    url: String,
    name: Option<String>,
    headers: Option<std::collections::BTreeMap<String, String>>,
    fetch_mode: Option<ProfileFetchMode>,
    import_token: Option<String>,
) -> Result<ProfileMeta, String> {
    let (raw_url, import_claim) = claim_import_input(import_token.as_deref(), &slot, Some(url))?;
    let trimmed_url = raw_url.trim().to_string();
    let headers = headers.unwrap_or_default();
    let mode = fetch_mode.unwrap_or_default();
    profile_store::validate_remote_url(&trimmed_url)?;
    profile_store::validate_profile_headers(&headers)?;

    // Perform network I/O without holding `state_lock`.
    let fetch_ctx = core.remote_fetch_context(mode).await;
    let (body, userinfo) =
        profile_store::fetch_remote_profile(&trimmed_url, &headers, fetch_ctx).await?;
    if !core.validate_candidate_yaml(&body).await? {
        return Err(t!("core.nodeParser.coreValidationUnavailable"));
    }

    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let meta = profile_store::save_fetched_remote_profile(
        &core.paths,
        trimmed_url,
        name,
        headers,
        mode,
        body,
        userinfo,
    )?;
    if let Some(claim) = import_claim {
        claim.finish();
    }
    core.invalidate_compose_cache();
    auto_activate_if_empty(&app, core.inner(), &meta.id).await?;
    crate::core::alerts::check_and_notify_profile_alerts(&app, &core.paths);
    Ok(redact_profile_meta(meta))
}

#[tauri::command]
pub async fn import_profile_local(
    app: AppHandle,
    core: State<'_, SharedCore>,
    slot: State<'_, crate::core::import::PendingNodeImportSlot>,
    name: String,
    yaml: String,
    import_token: Option<String>,
) -> Result<ProfileMeta, String> {
    let (resolved_yaml, import_claim) =
        claim_import_input(import_token.as_deref(), &slot, Some(yaml))?;
    if !core.validate_candidate_yaml(&resolved_yaml).await? {
        return Err(t!("core.nodeParser.coreValidationUnavailable"));
    }
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let meta = profile_store::import_local_profile(&core.paths, name, resolved_yaml)?;
    if let Some(claim) = import_claim {
        claim.finish();
    }
    core.invalidate_compose_cache();
    auto_activate_if_empty(&app, core.inner(), &meta.id).await?;
    Ok(redact_profile_meta(meta))
}

#[tauri::command]
pub async fn import_nodes_as_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    node_slot: State<'_, crate::core::import::PendingNodeImportSlot>,
    name: String,
    input: Option<String>,
    import_token: Option<String>,
) -> Result<ProfileMeta, String> {
    let (resolved_input, import_claim) =
        claim_import_input(import_token.as_deref(), &node_slot, input)?;
    let batch = crate::core::node_parser::parse_node_list(&resolved_input)?;
    let yaml = crate::core::node_parser::synthesize_profile_yaml(&batch)?;
    if !core.validate_candidate_yaml(&yaml).await? {
        return Err(t!("core.nodeParser.coreValidationUnavailable"));
    }

    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let meta = profile_store::import_local_profile(&core.paths, name, yaml)?;
    if let Some(claim) = import_claim {
        claim.finish();
    }
    core.invalidate_compose_cache();
    auto_activate_if_empty(&app, core.inner(), &meta.id).await?;
    Ok(redact_profile_meta(meta))
}

#[tauri::command]
pub async fn refresh_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<ProfileMeta, String> {
    profile_store::validate_profile_id(&id)?;
    let profile = profile_store::load_profiles(&core.paths)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;
    let (_, updated) = core
        .refresh_remote_profile_validated(&app, &id, &profile.name, true)
        .await?;
    crate::core::alerts::check_and_notify_profile_alerts(&app, &core.paths);
    Ok(redact_profile_meta(updated))
}

async fn restore_auto_update_setting(app: &AppHandle, core: &CoreManager, changed: bool) {
    if !changed {
        return;
    }
    let mut settings_guard = core.settings.lock().await;
    if !settings_guard.auto_update_profiles {
        settings_guard.auto_update_profiles = true;
        let _ = profile_store::save_settings(&core.paths, &settings_guard);
    }
    drop(settings_guard);
    core.publish_status(app).await;
}

#[tauri::command]
pub async fn rollback_profile_to_previous(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    disable_auto_update: Option<bool>,
) -> Result<ProfileMeta, String> {
    profile_store::validate_profile_id(&id)?;
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let current_meta = profile_store::load_profiles(&core.paths)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;
    let backup_yaml = profile_store::read_profile_yaml_backup(&core.paths, &id)?;
    let backup_meta = profile_store::read_profile_backup_meta(&core.paths, &id);
    let current_yaml = profile_store::read_profile_yaml(&core.paths, &id)?;
    let active_composition = {
        let comp = core.settings.lock().await.composition.clone();
        comp.contains(&id).then_some(comp)
    };
    if let Some(ref composition) = active_composition {
        let overrides = core.overrides.lock().await.clone();
        let mut yaml_overrides = std::collections::HashMap::new();
        yaml_overrides.insert(id.clone(), backup_yaml.clone());
        if !core
            .validate_candidate_composition(composition, &yaml_overrides, &overrides)
            .await?
        {
            return Err(t!("core.manager.coreValidationUnavailable"));
        }
        let info_node_filter = core.current_info_node_filter().await;
        let candidate = core.compose_for_with_labels_and_overrides(
            composition,
            &yaml_overrides,
            &std::collections::HashMap::new(),
            Some(&overrides),
            &info_node_filter,
        )?;
        core.validate_remote_bindings_strict(candidate.as_ref().map(|c| &c.topology), &overrides)
            .await?;
    } else {
        if !core.validate_candidate_yaml(&backup_yaml).await? {
            return Err(t!("core.manager.coreValidationUnavailable"));
        }
    }

    let disable_auto_update = disable_auto_update.unwrap_or(false);
    let auto_update_changed = {
        let mut settings_guard = core.settings.lock().await;
        let previous = settings_guard.auto_update_profiles;
        if disable_auto_update && previous {
            settings_guard.auto_update_profiles = false;
            if let Err(err) = profile_store::save_settings(&core.paths, &settings_guard) {
                settings_guard.auto_update_profiles = previous;
                return Err(err);
            }
            true
        } else {
            false
        }
    };
    let updated = match profile_store::commit_rolled_back_profile(&core.paths, &id, &backup_yaml) {
        Ok(updated) => updated,
        Err(err) => {
            restore_auto_update_setting(&app, core.inner().as_ref(), auto_update_changed).await;
            return Err(err);
        }
    };
    core.invalidate_compose_cache();
    if active_composition.is_some() {
        if let Err(err) = core.reload_or_start(&app).await {
            let _ = profile_store::write_profile_yaml(&core.paths, &id, &current_yaml);
            let _ = profile_store::restore_profile_meta(&core.paths, &current_meta);
            let _ = profile_store::write_profile_yaml_backup(&core.paths, &id, &backup_yaml);
            if let Some(meta) = &backup_meta {
                let _ = profile_store::write_profile_backup_meta(&core.paths, &id, meta);
            }
            restore_auto_update_setting(&app, core.inner().as_ref(), auto_update_changed).await;
            core.invalidate_compose_cache();
            // A failed reload fallback may have stopped the healthy old core.
            // Reapply the restored profile and report if recovery also fails.
            let recovery = match core.reload_or_start(&app).await {
                Ok(_) => None,
                Err(recover_err) => {
                    core.set_last_error(Some(recover_err.clone())).await;
                    Some(recover_err)
                }
            };
            return Err(match recovery {
                Some(recover_err) => format!(
                    "{err}; {}",
                    t!("core.manager.reloadFailedAfterUpdate", err = recover_err)
                ),
                None => err,
            });
        }
    }
    if auto_update_changed {
        core.publish_status(&app).await;
    }
    let _ = app.emit("profiles-updated", ());
    Ok(redact_profile_meta(updated))
}

fn append_source_policy_warnings(
    diagnostics: &mut ComposeDiagnostics,
    source_diagnostics: impl IntoIterator<Item = crate::core::models::Diagnostic>,
) {
    for diag in source_diagnostics {
        if diag.owner.kind != "source" {
            continue;
        }
        let duplicate = diagnostics.warnings.iter().any(|warning| {
            warning.code == diag.code
                && warning.owner == diag.owner
                && warning.params == diag.params
        });
        if !duplicate {
            diagnostics
                .warnings
                .extend(policy::diagnostics::localize_diagnostics(&[diag]));
        }
    }
}

#[tauri::command]
pub async fn get_composition_diagnostics(
    core: State<'_, SharedCore>,
) -> Result<ComposeDiagnostics, String> {
    let _state = core.state_lock.lock().await;
    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let composed = core.compose_current_with_overrides(&settings, &overrides, false)?;
    let Some(mut composed) = composed else {
        return Ok(ComposeDiagnostics::default());
    };
    let plan = policy::compile_with_info_node_filter(
        Some(&composed.topology),
        &overrides,
        settings.filter_info_nodes,
    );
    append_source_policy_warnings(&mut composed.diagnostics, plan.diagnostics);
    Ok(composed.diagnostics)
}

#[tauri::command]
pub async fn update_composition(
    app: AppHandle,
    core: State<'_, SharedCore>,
    composition: ProfileComposition,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let cleaned = composition.deduped();
    let profiles = profile_store::load_profiles(&core.paths);
    for source in &cleaned.sources {
        if !profiles.iter().any(|p| p.id == source.profile_id) {
            return Err(t!("commands.profileNotFound"));
        }
    }
    let overrides = core.overrides.lock().await.clone();
    let info_node_filter = core.current_info_node_filter().await;
    let candidate = core.compose_for_with_overrides(
        &cleaned,
        &std::collections::HashMap::new(),
        &overrides,
        &info_node_filter,
    )?;
    core.validate_remote_bindings_strict(
        candidate.as_ref().map(|output| &output.topology),
        &overrides,
    )
    .await?;

    let previous_settings = {
        let mut settings_guard = core.settings.lock().await;
        let old = settings_guard.clone();
        settings_guard.set_composition(cleaned);
        if let Err(err) = profile_store::save_settings(&core.paths, &settings_guard) {
            *settings_guard = old;
            return Err(err);
        }
        old
    };

    core.invalidate_compose_cache();
    match core.reload_or_start(&app).await {
        Ok(status) => Ok(status),
        Err(err) => {
            {
                let mut settings_guard = core.settings.lock().await;
                *settings_guard = previous_settings;
                let _ = profile_store::save_settings(&core.paths, &settings_guard);
            }
            core.invalidate_compose_cache();
            let recovery = core.reload_or_start(&app).await.err();
            Err(match recovery {
                Some(recover_err) => format!("{err}; {recover_err}"),
                None => err,
            })
        }
    }
}

#[tauri::command]
pub async fn activate_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<RuntimeStatus, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let profiles = profile_store::load_profiles(&core.paths);
    if !profiles.iter().any(|p| p.id == id) {
        return Err(t!("commands.profileNotFound"));
    }
    let overrides = core.overrides.lock().await.clone();
    let candidate_composition = ProfileComposition {
        sources: vec![CompositionSource {
            profile_id: id.clone(),
            mode: CompositionSourceMode::Full,
            dialer_proxy: None,
        }],
    };
    let info_node_filter = core.current_info_node_filter().await;
    let candidate = core.compose_for_with_overrides(
        &candidate_composition,
        &std::collections::HashMap::new(),
        &overrides,
        &info_node_filter,
    )?;
    core.validate_remote_bindings_strict(
        candidate.as_ref().map(|output| &output.topology),
        &overrides,
    )
    .await?;
    let previous_settings = {
        let mut settings_guard = core.settings.lock().await;
        let old = settings_guard.clone();
        settings_guard.set_composition(ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: id.clone(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        });
        if let Err(err) = profile_store::save_settings(&core.paths, &settings_guard) {
            *settings_guard = old;
            return Err(err);
        }
        old
    };

    core.invalidate_compose_cache();
    match core.reload_or_start(&app).await {
        Ok(status) => Ok(status),
        Err(err) => {
            {
                let mut settings_guard = core.settings.lock().await;
                *settings_guard = previous_settings;
                let _ = profile_store::save_settings(&core.paths, &settings_guard);
            }
            core.invalidate_compose_cache();
            let recovery = core.reload_or_start(&app).await.err();
            Err(match recovery {
                Some(recover_err) => format!("{err}; {recover_err}"),
                None => err,
            })
        }
    }
}

fn profile_yaml_for_view(paths: &crate::core::paths::AppPaths, id: &str) -> Result<String, String> {
    profile_store::validate_profile_id(id)?;
    let profile = profile_store::load_profiles(paths)
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;
    let yaml = profile_store::read_profile_yaml(paths, id)?;
    if profile.profile_type == "remote" {
        crate::core::effective_config::redact_profile_yaml(&yaml)
    } else {
        Ok(yaml)
    }
}

#[tauri::command]
pub async fn get_profile_yaml(core: State<'_, SharedCore>, id: String) -> Result<String, String> {
    profile_yaml_for_view(&core.paths, &id)
}

#[tauri::command]
pub async fn save_profile_yaml(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    yaml: String,
) -> Result<ProfileMeta, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let mut profiles = profile_store::load_profiles(&core.paths);
    let idx = profiles
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| t!("commands.profileNotFound"))?;
    if profiles[idx].profile_type == "remote" {
        return Err(t!("commands.remoteProfileNotEditable"));
    }

    serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&yaml)
        .map_err(|e| t!("commands.yamlSyntaxError", e = e))?;

    let (composition, info_node_filter) = {
        let settings = core.settings.lock().await;
        (
            settings.composition.clone(),
            InfoNodeFilter::from_settings(&settings),
        )
    };
    if composition.contains(&id) {
        let overrides = core.overrides.lock().await.clone();
        let mut yaml_overrides = std::collections::HashMap::new();
        yaml_overrides.insert(id.clone(), yaml.clone());
        let candidate = core.compose_for_with_labels_and_overrides(
            &composition,
            &yaml_overrides,
            &std::collections::HashMap::new(),
            Some(&overrides),
            &info_node_filter,
        )?;
        core.validate_remote_bindings_strict(candidate.as_ref().map(|c| &c.topology), &overrides)
            .await?;
    }

    let backup = profile_store::read_profile_yaml(&core.paths, &id).ok();
    let previous_profiles = profiles.clone();
    profile_store::write_profile_yaml(&core.paths, &id, &yaml)?;
    let is_active = core.settings.lock().await.composition.contains(&id);

    let (node_count, rule_count) = count_yaml_entities(&yaml);
    profiles[idx].updated_at = Utc::now().timestamp_millis();
    profiles[idx].node_count = node_count;
    profiles[idx].rule_count = rule_count;
    let updated = profiles[idx].clone();
    let restore_yaml = || -> Result<(), String> {
        match backup.as_deref() {
            Some(previous) => profile_store::write_profile_yaml(&core.paths, &id, previous),
            None => match fs::remove_file(core.paths.profile_yaml(&id)) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            },
        }
    };
    if let Err(err) = profile_store::save_profiles(&core.paths, &profiles) {
        let rollback = restore_yaml();
        return Err(match rollback {
            Ok(()) => err,
            Err(rollback_err) => format!("{err}; {rollback_err}"),
        });
    }
    core.invalidate_compose_cache();
    if is_active {
        if let Err(err) = core.reload_or_start(&app).await {
            let yaml_restore = restore_yaml();
            let index_restore = profile_store::save_profiles(&core.paths, &previous_profiles);
            core.invalidate_compose_cache();
            let recovery = core.reload_or_start(&app).await.err();
            let mut combined = err;
            if let Err(error) = yaml_restore.and(index_restore) {
                combined = format!("{combined}; {error}");
            }
            if let Some(recover_err) = recovery {
                combined = format!("{combined}; {recover_err}");
            }
            return Err(combined);
        }
    }
    Ok(redact_profile_meta(updated))
}

#[tauri::command]
pub async fn delete_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<(), String> {
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let overrides = core.overrides.lock().await.clone();
    let blocking = policy::profile_reference_labels(&overrides, &id);
    if !blocking.is_empty() {
        let sep = t!("commands.listSeparator");
        return Err(t!(
            "commands.profileStillReferenced",
            owners = blocking.join(&sep)
        ));
    }

    let current_composition = { core.settings.lock().await.composition.clone() };
    let referencing_sources: Vec<String> = current_composition
        .sources
        .iter()
        .filter(|source| source.profile_id != id)
        .filter(|source| {
            matches!(
                source.dialer_proxy.as_ref(),
                Some(GroupTargetRef::ProfileDefault { profile_id })
                    | Some(GroupTargetRef::ProfileGroup { profile_id, .. })
                    if profile_id == &id
            )
        })
        .map(|source| source.profile_id.clone())
        .collect();
    if !referencing_sources.is_empty() {
        let sep = t!("commands.listSeparator");
        return Err(t!(
            "commands.profileReferencedByDialer",
            owners = referencing_sources.join(&sep)
        ));
    }
    if current_composition.contains(&id) {
        let mut next = current_composition;
        next.sources.retain(|source| source.profile_id != id);
        let info_node_filter = core.current_info_node_filter().await;
        let candidate = core.compose_for_with_overrides(
            &next,
            &std::collections::HashMap::new(),
            &overrides,
            &info_node_filter,
        )?;
        policy::compile_validated_with_info_node_filter(
            candidate.as_ref().map(|c| &c.topology),
            &overrides,
            info_node_filter.enabled,
        )?;
        core.validate_remote_bindings_strict(candidate.as_ref().map(|c| &c.topology), &overrides)
            .await?;
    }

    let previous_settings = { core.settings.lock().await.clone() };
    let deletion_snapshot = profile_store::capture_profile_deletion_snapshot(&core.paths, &id)?;
    profile_store::delete_profile(&core.paths, &id)?;

    let composition_changed = previous_settings.composition.contains(&id);
    if composition_changed {
        let mut next_settings = previous_settings.clone();
        let mut next = next_settings.composition.clone();
        next.sources.retain(|source| source.profile_id != id);
        next_settings.set_composition(next);
        if let Err(err) = profile_store::save_settings(&core.paths, &next_settings) {
            let rollback = profile_store::restore_deleted_profile(&deletion_snapshot);
            return Err(match rollback {
                Ok(()) => err,
                Err(rb_err) => format!("{err}; {rb_err}"),
            });
        }
        *core.settings.lock().await = next_settings;
    }

    core.invalidate_compose_cache();
    if composition_changed {
        if let Err(err) = core.reload_or_start(&app).await {
            let restore_files = profile_store::restore_deleted_profile(&deletion_snapshot);
            let restore_settings = profile_store::save_settings(&core.paths, &previous_settings);
            if restore_settings.is_ok() {
                *core.settings.lock().await = previous_settings.clone();
            }
            core.invalidate_compose_cache();
            let recovery = core.reload_or_start(&app).await.err();
            let mut combined = err;
            if let Err(rb_err) = restore_files {
                combined = format!("{combined}; {rb_err}");
            }
            if let Err(rb_err) = restore_settings {
                combined = format!("{combined}; {rb_err}");
            }
            if let Some(recover_err) = recovery {
                combined = format!("{combined}; {recover_err}");
            }
            return Err(combined);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn clone_profile_to_local(
    core: State<'_, SharedCore>,
    id: String,
    name: Option<String>,
) -> Result<ProfileMeta, String> {
    let _state = core.state_lock.lock().await;
    profile_store::clone_profile_to_local(&core.paths, &id, name).map(redact_profile_meta)
}

#[tauri::command]
pub async fn update_profile_meta(
    core: State<'_, SharedCore>,
    id: String,
    name: String,
    url: Option<String>,
    headers: Option<std::collections::BTreeMap<String, String>>,
    fetch_mode: Option<ProfileFetchMode>,
) -> Result<ProfileMeta, String> {
    let _state = core.state_lock.lock().await;
    let updated =
        profile_store::update_profile_meta(&core.paths, &id, name, url, headers, fetch_mode)?;
    core.invalidate_compose_cache();
    Ok(redact_profile_meta(updated))
}

#[tauri::command]
pub async fn get_policy_workspace(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<PolicyWorkspace, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let settings = core.settings.lock().await.clone();
    if let Some(overrides) = core.try_complete_pending_migration(&settings).await {
        if let Err(err) = core.reload_or_start(&app).await {
            eprintln!("[vanta] reload after deferred v1 migration failed: {err}");
        }
        let revision = core.next_overrides_revision();
        let _ = app.emit(
            "overrides-updated",
            OverridesUpdatedEvent {
                overrides,
                revision,
                source: "migration".to_string(),
            },
        );
    }
    let overrides = core.overrides.lock().await.clone();
    let migration_report = core.migration_report.lock().await.clone();
    let topology = if settings.composition.is_empty() {
        ComposedTopology::from_base_yaml()
    } else {
        core.compose_current_with_overrides(&settings, &overrides, true)?
            .map(|output| output.topology)
            .ok_or_else(|| t!("commands.buildTopologyFailed"))?
    };
    let rule_composed = compose_active_yaml(&core, &settings, &overrides);
    let sources = core.sources.lock().await.clone();
    let rule_workspace = assemble_rule_workspace(
        &core.paths,
        &profile_store::load_profiles(&core.paths),
        &settings,
        &overrides,
        &sources,
        rule_composed,
    );
    let mut workspace = policy::build_workspace(
        &topology,
        &overrides,
        migration_report.as_deref(),
        settings.filter_info_nodes,
    );
    workspace.rule_workspace = rule_workspace;
    Ok(workspace)
}

#[tauri::command]
pub async fn dismiss_migration_report(core: State<'_, SharedCore>) -> Result<(), String> {
    *core.migration_report.lock().await = None;
    profile_store::delete_migration_report(&core.paths);
    Ok(())
}

#[tauri::command]
pub async fn get_overrides(core: State<'_, SharedCore>) -> Result<OverrideFileV2, String> {
    Ok(core.overrides.lock().await.clone())
}

#[tauri::command]
pub async fn test_rule_match(
    core: State<'_, SharedCore>,
    input: String,
    rules: Option<Vec<Rule>>,
) -> Result<RuleTestResult, String> {
    if input.trim().is_empty() {
        return Err(t!("commands.enterDomainUrlOrIp"));
    }
    let settings = core.settings.lock().await.clone();
    let mut overrides = core.overrides.lock().await.clone();
    if let Some(rules) = rules {
        overrides.rules = rules;
    }
    let sources = core.sources.lock().await.clone();
    let composed = compose_active_yaml(&core, &settings, &overrides)?;
    let mut planned = build_rule_plan_from_composed_with_sources(
        composed.as_ref(),
        &settings,
        &overrides,
        &sources,
        &core.paths,
    )?;
    crate::core::sources::compile::expand_rule_plan_remote_rules(
        &core.paths,
        &sources,
        &mut planned,
    );
    Ok(crate::core::rule_test::evaluate(&planned, &input))
}

/// Evaluate a candidate rule both on its own and inside the full draft list.
#[allow(clippy::too_many_arguments)]
fn evaluate_rule_preflight(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    current: &OverrideFileV2,
    own: &Rule,
    draft: Vec<Rule>,
    input: &str,
    sources: &crate::core::sources::SourcesFile,
    paths: &crate::core::paths::AppPaths,
) -> Result<RuleTestPair, String> {
    let plan_with = |rules: Vec<Rule>| {
        let overrides = OverrideFileV2 {
            rules,
            ..current.clone()
        };
        let mut planned = build_rule_plan_from_composed_with_sources(
            composed, settings, &overrides, sources, paths,
        )?;
        crate::core::sources::compile::expand_rule_plan_remote_rules(paths, sources, &mut planned);
        Ok::<_, String>(planned)
    };
    let own_plan = plan_with(vec![own.clone()])?;
    let full_plan = plan_with(draft)?;
    Ok(RuleTestPair {
        own: crate::core::rule_test::evaluate(&own_plan, input),
        full: crate::core::rule_test::evaluate(&full_plan, input),
    })
}

#[tauri::command]
pub async fn test_rule_match_preflight(
    core: State<'_, SharedCore>,
    input: String,
    own_rule: Rule,
    rules: Option<Vec<Rule>>,
) -> Result<RuleTestPair, String> {
    if input.trim().is_empty() {
        return Err(t!("commands.enterDomainUrlOrIp"));
    }
    let settings = core.settings.lock().await.clone();
    let current = core.overrides.lock().await.clone();
    let sources = core.sources.lock().await.clone();
    let composed = compose_active_yaml(&core, &settings, &current)?;
    let draft = rules.unwrap_or_else(|| current.rules.clone());
    evaluate_rule_preflight(
        composed.as_ref(),
        &settings,
        &current,
        &own_rule,
        draft,
        &input,
        &sources,
        &core.paths,
    )
}

#[tauri::command]
pub async fn get_rule_workspace(core: State<'_, SharedCore>) -> Result<RuleWorkspace, String> {
    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let profiles = profile_store::load_profiles(&core.paths);
    let sources = core.sources.lock().await.clone();
    let composed = compose_active_yaml(&core, &settings, &overrides);
    Ok(assemble_rule_workspace(
        &core.paths,
        &profiles,
        &settings,
        &overrides,
        &sources,
        composed,
    ))
}

fn assemble_rule_workspace(
    paths: &AppPaths,
    profiles: &[ProfileMeta],
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    composed: Result<Option<ComposeOutput>, String>,
) -> RuleWorkspace {
    let (profile_rules, profile_rules_error) =
        raw_profile_rules(paths, profiles, &settings.composition.sources);
    let (expected_rules, expected_rules_error) = match composed {
        Ok(composed) => (
            expected_rule_plan(paths, settings, overrides, sources, composed.as_ref()),
            None,
        ),
        Err(error) => (Vec::new(), Some(error)),
    };

    let active_profiles: Vec<&ProfileMeta> = settings
        .composition
        .sources
        .iter()
        .filter_map(|source| profiles.iter().find(|p| p.id == source.profile_id))
        .collect();
    let primary = active_profiles.first().copied();
    let profile_updated_at = active_profiles
        .iter()
        .map(|profile| profile.updated_at)
        .max()
        .unwrap_or(0);

    RuleWorkspace {
        profile_id: primary.map(|profile| profile.id.clone()),
        profile_name: primary.map(|profile| profile.name.clone()),
        profile_updated_at,
        profile_rules,
        profile_rules_error,
        expected_rules,
        expected_rules_error,
    }
}

fn expected_rule_plan(
    paths: &AppPaths,
    settings: &AppSettings,
    overrides: &OverrideFileV2,
    sources: &SourcesFile,
    composed: Option<&ComposeOutput>,
) -> Vec<PlannedRule> {
    let compiled = policy::compile_with_info_node_filter(
        composed.map(|output| &output.topology),
        overrides,
        settings.filter_info_nodes,
    );
    let remote = compile_remote_for_composed(
        composed,
        &compiled,
        overrides,
        sources,
        paths,
        settings.filter_info_nodes,
    );
    let mut expected_rules =
        build_rule_plan_from_compiled_with_remote(composed, settings, &compiled, &remote);
    crate::core::sources::compile::expand_rule_plan_remote_rules(
        paths,
        sources,
        &mut expected_rules,
    );
    expected_rules
}

/// Raw `rules:` entries from each enabled profile, untouched by composition or policy overrides.
fn raw_profile_rules(
    paths: &AppPaths,
    profiles: &[ProfileMeta],
    sources: &[CompositionSource],
) -> (Vec<PlannedRule>, Option<String>) {
    let mut rules = Vec::new();
    let mut errors = Vec::new();
    for source in sources {
        let label = profiles
            .iter()
            .find(|profile| profile.id == source.profile_id)
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| source.profile_id.clone());
        let raw_yaml = match profile_store::read_profile_yaml(paths, &source.profile_id) {
            Ok(raw_yaml) => raw_yaml,
            Err(err) => {
                errors.push(format!("{label}: {err}"));
                continue;
            }
        };
        for line in profile_store::extract_raw_rules(&raw_yaml) {
            rules.push(PlannedRule {
                id: format!("profile:{}", rules.len()),
                line,
                source: RuleSource::Profile,
                source_profile_id: Some(source.profile_id.clone()),
                source_profile_name: Some(label.clone()),
                rewritten_from: None,
            });
        }
    }
    let error = (!errors.is_empty()).then(|| errors.join("; "));
    (rules, error)
}

/// Authoritative v2 apply transaction:
/// 1. Serialize under `state_lock`
/// 2. Pure `policy::compile_with_info_node_filter()` — any Error rejects immediately without disk writes
/// 3. Synthesize YAML and run `mihomo -t` — failure returns `runtime-config-invalid` without disk writes
/// 4. Atomically write `overrides.json` and update memory — write failure returns `overrides-write-failed`
/// 5. Run `reload_or_start` — failure rolls back memory & disk and returns `reload-failed`
fn apply_runtime_error(code: &str, message: String) -> ApplyRuntimeError {
    ApplyRuntimeError {
        code: code.to_string(),
        message,
    }
}

fn rejected_apply_result(
    diagnostics: Vec<LocalizedDiagnostic>,
    summaries: Vec<CompiledPolicySummary>,
    runtime_error: Option<ApplyRuntimeError>,
) -> ApplyOverridesResult {
    ApplyOverridesResult {
        applied: false,
        status: None,
        diagnostics,
        summaries,
        runtime_error,
        revision: None,
    }
}

#[tauri::command]
pub async fn apply_overrides(
    app: AppHandle,
    core: State<'_, SharedCore>,
    draft: OverrideFileV2,
    source: Option<String>,
) -> Result<ApplyOverridesResult, String> {
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;

    // Never overwrite a config written by a newer app version; keep the original file intact.
    let disk_outcome = profile_store::load_global_overrides_disk_outcome(&core.paths);
    let pending_v1_raw = match &disk_outcome {
        profile_store::OverridesDiskOutcome::UnsupportedVersion(version) => {
            return Err(t!("commands.policyConfigNewerVersion", version = *version));
        }
        profile_store::OverridesDiskOutcome::LegacyV1 { raw_json, .. } => Some(raw_json.clone()),
        _ => None,
    };

    let settings = core.settings.lock().await.clone();
    let sources = core.sources.lock().await.clone();
    let composed = core.compose_current_with_overrides(&settings, &draft, false)?;
    let plan = policy::compile_with_info_node_filter(
        composed.as_ref().map(|output| &output.topology),
        &draft,
        settings.filter_info_nodes,
    );
    let remote = compile_remote_for_composed(
        composed.as_ref(),
        &plan,
        &draft,
        &sources,
        &core.paths,
        settings.filter_info_nodes,
    );
    let mut diagnostics = plan.diagnostics.clone();
    diagnostics.extend(remote.diagnostics.clone());
    let localized = policy::diagnostics::localize_diagnostics(&diagnostics);

    if plan.has_errors() || remote.has_errors() {
        return Ok(rejected_apply_result(localized, plan.policies, None));
    }

    let synthesized = match merge_config_yaml_with_plan_and_sources(
        composed.as_ref(),
        &settings,
        &plan,
        &draft,
        &sources,
        &core.paths,
    ) {
        Ok(yaml) => yaml,
        Err(err) => {
            return Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error("runtime-config-invalid", err)),
            ));
        }
    };

    match core
        .validate_synthesized_yaml_with_mihomo(&synthesized)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error(
                    "runtime-config-invalid",
                    t!("core.manager.coreValidationUnavailable"),
                )),
            ));
        }
        Err(err) => {
            return Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error("runtime-config-invalid", err)),
            ));
        }
    }

    let prev_memory = core.overrides.lock().await.clone();
    // Preserve the exact raw file so a failed reload can restore it byte-for-byte
    // (including legacy v1 or corrupt content that cannot be represented as v2).
    let previous_persisted = fs::read_to_string(&core.paths.overrides_file).ok();
    if let Some(raw_json) = pending_v1_raw {
        if let Err(err) = profile_store::write_v1_backup_if_absent(&core.paths, &raw_json) {
            return Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error("overrides-write-failed", err)),
            ));
        }
    }

    if let Err(err) = profile_store::save_global_overrides(&core.paths, &draft) {
        return Ok(rejected_apply_result(
            localized,
            plan.policies,
            Some(apply_runtime_error("overrides-write-failed", err)),
        ));
    }

    {
        let mut guard = core.overrides.lock().await;
        *guard = draft.clone();
    }

    match core.reload_or_start(&app).await {
        Ok(status) => {
            core.clear_pending_v1_migration().await;
            let revision = core.next_overrides_revision();
            let event_source = source
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "apply".to_string());
            let _ = app.emit(
                "overrides-updated",
                OverridesUpdatedEvent {
                    overrides: draft,
                    revision,
                    source: event_source,
                },
            );
            Ok(ApplyOverridesResult {
                applied: true,
                status: Some(status),
                diagnostics: localized,
                summaries: plan.policies,
                runtime_error: None,
                revision: Some(revision),
            })
        }
        Err(err) => {
            {
                let mut guard = core.overrides.lock().await;
                *guard = prev_memory;
            }
            let restore_file = match previous_persisted {
                Some(raw) => {
                    crate::core::storage::atomic_write_text(&core.paths.overrides_file, &raw, false)
                }
                None => match fs::remove_file(&core.paths.overrides_file) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(error.to_string()),
                },
            };
            let mut combined = err;
            if let Err(restore_err) = restore_file {
                combined = format!("{combined}; {restore_err}");
            }
            // The failed reload may have stopped the previously healthy core.
            // Reapply the restored on-disk overrides/memory state so recovery
            // failures are reported instead of leaving Vanta silently offline.
            if let Err(recover_err) = core.reload_or_start(&app).await {
                core.set_last_error(Some(recover_err.clone())).await;
                combined = format!(
                    "{combined}; {}",
                    t!("core.manager.reloadFailedAfterUpdate", err = recover_err)
                );
            }
            Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error("reload-failed", combined)),
            ))
        }
    }
}

#[tauri::command]
pub async fn get_traffic_stats(
    core: State<'_, SharedCore>,
    days: Option<u32>,
) -> Result<TrafficStats, String> {
    let root = core.paths.root.clone();
    let days = days.unwrap_or(30);
    tokio::task::spawn_blocking(move || traffic_stats::load_traffic_stats(&root, days))
        .await
        .map_err(|e| t!("commands.readTrafficStatsTaskFailed", e = e))?
}

#[tauri::command]
pub async fn get_traffic_quarters(
    core: State<'_, SharedCore>,
    day: Option<String>,
) -> Result<TrafficQuarters, String> {
    let root = core.paths.root.clone();
    tokio::task::spawn_blocking(move || traffic_stats::load_traffic_quarters(&root, day.as_deref()))
        .await
        .map_err(|e| t!("commands.readTrafficTrendTaskFailed", e = e))?
}

#[tauri::command]
pub async fn clear_traffic_stats(core: State<'_, SharedCore>) -> Result<(), String> {
    let root = core.paths.root.clone();
    tokio::task::spawn_blocking(move || traffic_stats::clear_traffic_stats(&root))
        .await
        .map_err(|e| t!("commands.trafficStatsClearTaskFailed", e = e))?
}

#[tauri::command]
pub async fn list_running_apps(
    core: State<'_, SharedCore>,
) -> Result<Vec<crate::core::models::RunningAppInfo>, String> {
    traffic_stats::list_running_apps(&core).await
}

#[tauri::command]
pub fn get_global_shortcut_status(
    app: AppHandle,
) -> Vec<crate::core::models::GlobalShortcutActionStatus> {
    crate::core::shortcuts::current_status(&app)
}

#[tauri::command]
pub async fn import_local_geodata(
    app: AppHandle,
    core: State<'_, SharedCore>,
    source_path: String,
) -> Result<LocalGeodataImportResult, String> {
    core.import_local_geodata(&app, std::path::Path::new(&source_path))
        .await
}

#[tauri::command]
pub async fn get_recent_logs(
    core: State<'_, SharedCore>,
    limit: Option<usize>,
) -> Result<Vec<LogRecord>, String> {
    let logs = core.logs.clone();
    let limit = limit.unwrap_or(500).clamp(1, 5000);
    tokio::task::spawn_blocking(move || logs.recent(limit))
        .await
        .map_err(|e| t!("commands.readLogsTaskFailed", e = e))
}

#[tauri::command]
pub async fn export_logs(core: State<'_, SharedCore>) -> Result<LogExport, String> {
    let logs = core.logs.clone();
    tokio::task::spawn_blocking(move || logs.export())
        .await
        .map_err(|e| t!("commands.exportLogsTaskFailed", e = e))?
}

#[tauri::command]
pub async fn clear_logs(core: State<'_, SharedCore>) -> Result<(), String> {
    let logs = core.logs.clone();
    tokio::task::spawn_blocking(move || logs.clear())
        .await
        .map_err(|e| t!("commands.clearLogsTaskFailed", e = e))?
}

use crate::core::net_interfaces::is_virtual_interface_name;

fn filter_lan_interfaces(raw: Vec<(String, std::net::IpAddr)>) -> Vec<LanAddress> {
    let mut seen = std::collections::HashSet::new();
    let mut list: Vec<(bool, LanAddress)> = Vec::new();
    for (iface, addr) in raw {
        let std::net::IpAddr::V4(v4) = addr else {
            continue;
        };
        if v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() {
            continue;
        }
        if is_virtual_interface_name(&iface) {
            continue;
        }
        let ip_str = v4.to_string();
        if !seen.insert(ip_str.clone()) {
            continue;
        }
        list.push((
            v4.is_private(),
            LanAddress {
                interface: iface,
                ip: ip_str,
            },
        ));
    }
    list.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.interface.cmp(&b.1.interface))
            .then_with(|| a.1.ip.cmp(&b.1.ip))
    });
    list.into_iter().map(|(_, item)| item).collect()
}

#[tauri::command]
pub async fn list_lan_addresses() -> Result<Vec<LanAddress>, String> {
    tokio::task::spawn_blocking(|| {
        let addrs =
            if_addrs::get_if_addrs().map_err(|e| t!("commands.listLanAddressesFailed", e = e))?;
        let raw = addrs
            .into_iter()
            .map(|iface| (iface.name, iface.addr.ip()))
            .collect();
        Ok(filter_lan_interfaces(raw))
    })
    .await
    .map_err(|e| t!("commands.listLanAddressesFailed", e = e))?
}

#[cfg(test)]
mod tests {
    use super::{
        assemble_rule_workspace, claim_import_input, evaluate_rule_preflight, persist_proxy_mode,
        raw_profile_rules, runtime_config_changed,
    };
    use crate::core::composer::{compose_sources, ComposeOptions, SourceInput};
    use crate::core::models::{
        AppSettings, CompositionSource, CompositionSourceMode, OverrideFileV2, ProfileFetchMode,
        ProfileMeta, Rule, RuleSource, TargetRef,
    };
    use crate::core::paths::AppPaths;
    use crate::core::profile_store;
    use std::collections::BTreeMap;

    #[test]
    fn policy_workspace_serializes_embedded_rule_workspace() {
        let topology = crate::core::composer::ComposedTopology::from_base_yaml();
        let workspace = crate::core::policy::build_workspace(
            &topology,
            &OverrideFileV2::default(),
            None,
            false,
        );
        let value = serde_json::to_value(workspace).unwrap();
        assert!(value.get("ruleWorkspace").is_some());
        assert!(value["ruleWorkspace"].get("expectedRules").is_some());
    }

    #[test]
    fn import_token_blocks_concurrent_claims_but_allows_retry_until_consumed() {
        let slot = crate::core::import::PendingNodeImportSlot::default();
        slot.set(
            "tok-retry".to_string(),
            "https://example.com/token".to_string(),
        );
        let (first, claim) = claim_import_input(Some("tok-retry"), &slot, None).unwrap();
        assert_eq!(first, "https://example.com/token");
        assert!(
            claim_import_input(Some("tok-retry"), &slot, None).is_err(),
            "concurrent submit with the same token must not import twice"
        );
        drop(claim);
        let (second, claim) = claim_import_input(Some("tok-retry"), &slot, None)
            .expect("dropped failed attempt must leave token usable for retry");
        assert_eq!(first, second);
        claim.unwrap().finish();
        assert!(claim_import_input(Some("tok-retry"), &slot, None).is_err());
    }

    fn profile_meta(id: &str, name: &str) -> ProfileMeta {
        ProfileMeta {
            id: id.to_string(),
            name: name.to_string(),
            url: None,
            headers: BTreeMap::new(),
            fetch_mode: ProfileFetchMode::Auto,
            profile_type: "local".to_string(),
            updated_at: 0,
            used_bytes: 0,
            total_bytes: 0,
            expire_at: None,
            node_count: 0,
            rule_count: 0,
            has_previous_version: false,
        }
    }

    fn composed_from(raw: &str) -> crate::core::composer::ComposeOutput {
        compose_sources(
            &[SourceInput {
                profile_id: "p",
                label: "P",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
                dialer_proxy: None,
            }],
            &ComposeOptions::default(),
        )
        .unwrap()
    }

    #[test]
    fn profile_rules_are_raw_and_keep_source_order() {
        let root = std::env::temp_dir().join(format!(
            "vanta-raw-profile-rules-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        profile_store::write_profile_yaml(
            &paths,
            "p1",
            "rules:\n  - DOMAIN-SUFFIX,openai.com,Proxy\n  - MATCH,Proxy\n",
        )
        .unwrap();
        profile_store::write_profile_yaml(&paths, "p2", "rules:\n  - IP-CIDR,1.1.1.0/24,DIRECT\n")
            .unwrap();
        let profiles = vec![profile_meta("p1", "机场A"), profile_meta("p2", "机场B")];
        let sources = vec![
            CompositionSource {
                profile_id: "p1".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            },
            CompositionSource {
                profile_id: "p2".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            },
        ];

        let (rules, error) = raw_profile_rules(&paths, &profiles, &sources);
        assert!(error.is_none());
        let lines: Vec<&str> = rules.iter().map(|rule| rule.line.as_str()).collect();
        assert_eq!(
            lines,
            vec![
                "DOMAIN-SUFFIX,openai.com,Proxy",
                "MATCH,Proxy",
                "IP-CIDR,1.1.1.0/24,DIRECT",
            ]
        );
        assert_eq!(rules[0].source, RuleSource::Profile);
        assert_eq!(rules[0].source_profile_id.as_deref(), Some("p1"));
        assert_eq!(rules[0].source_profile_name.as_deref(), Some("机场A"));
        assert_eq!(rules[2].source_profile_name.as_deref(), Some("机场B"));
        assert!(rules.iter().all(|rule| rule.rewritten_from.is_none()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn assembled_workspace_keeps_raw_rules_when_policy_rewrites_or_composition_fails() {
        use crate::core::models::{
            Egress, NodeRef, Policy, ProfileGroupRef, Scheduler, OVERRIDES_VERSION_V2,
        };
        use crate::core::sources::SourcesFile;

        const RAW: &str = r#"
proxies:
  - { name: "HK 01", type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["HK 01", "DIRECT"]
  - name: "流媒体"
    type: select
    proxies: ["HK 01", "节点选择"]
rules:
  - DOMAIN-SUFFIX,netflix.com,流媒体
  - MATCH,节点选择
"#;
        let root = std::env::temp_dir().join(format!(
            "vanta-rule-workspace-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        profile_store::write_profile_yaml(&paths, "p1", RAW).unwrap();
        let profiles = vec![profile_meta("p1", "机场A")];
        let mut settings = AppSettings::default();
        settings.composition.sources = vec![CompositionSource {
            profile_id: "p1".to_string(),
            mode: CompositionSourceMode::Full,
            dialer_proxy: None,
        }];
        let overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![Policy {
                id: "pol-media001".into(),
                name: "流媒体精选".into(),
                enabled: true,
                egress: Egress::Manual {
                    nodes: vec![NodeRef::Node {
                        name: "HK 01".into(),
                    }],
                },
                scheduler: Scheduler::Select,
                merged_groups: vec![ProfileGroupRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "流媒体".into(),
                }],
                matched_rules: vec![],
                placements: vec![],
            }],
            rules: vec![],
        };
        let composed = compose_sources(
            &[SourceInput {
                profile_id: "p1",
                label: "机场A",
                mode: CompositionSourceMode::Full,
                raw_yaml: RAW,
                dialer_proxy: None,
            }],
            &ComposeOptions::default(),
        );

        let workspace = assemble_rule_workspace(
            &paths,
            &profiles,
            &settings,
            &overrides,
            &SourcesFile::default(),
            composed.map(Some),
        );
        let raw_lines: Vec<&str> = workspace
            .profile_rules
            .iter()
            .map(|rule| rule.line.as_str())
            .collect();
        assert_eq!(
            raw_lines,
            vec!["DOMAIN-SUFFIX,netflix.com,流媒体", "MATCH,节点选择"]
        );
        assert!(workspace.profile_rules_error.is_none());
        assert!(workspace.expected_rules.iter().any(|rule| {
            rule.line == "DOMAIN-SUFFIX,netflix.com,流媒体精选"
                && rule.rewritten_from.as_deref() == Some("流媒体")
        }));
        assert!(workspace.expected_rules_error.is_none());

        let failed = assemble_rule_workspace(
            &paths,
            &profiles,
            &settings,
            &overrides,
            &SourcesFile::default(),
            Err("compose failed".to_string()),
        );
        assert_eq!(failed.profile_rules.len(), 2);
        assert!(failed.profile_rules_error.is_none());
        assert!(failed.expected_rules.is_empty());
        assert_eq!(
            failed.expected_rules_error.as_deref(),
            Some("compose failed")
        );

        let mut partial_settings = settings.clone();
        partial_settings
            .composition
            .sources
            .push(CompositionSource {
                profile_id: "missing".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            });
        let partial = assemble_rule_workspace(
            &paths,
            &profiles,
            &partial_settings,
            &overrides,
            &SourcesFile::default(),
            Ok(None),
        );
        assert_eq!(partial.profile_rules.len(), 2);
        assert!(partial
            .profile_rules_error
            .as_deref()
            .is_some_and(|error| error.contains("missing")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn automation_toggles_do_not_require_reload() {
        let base = AppSettings::default();
        let mut next = base.clone();
        next.auto_test_on_startup = false;
        next.auto_test_on_enter = false;
        next.auto_test_interval_min = 0;
        next.auto_update_profiles = false;
        next.profile_update_interval_hours = 24;
        next.silent_start = true;
        assert!(!runtime_config_changed(&base, &next));
    }

    #[test]
    fn runtime_fields_still_require_reload() {
        let base = AppSettings::default();

        let mut port_changed = base.clone();
        port_changed.mixed_port = 7999;
        assert!(runtime_config_changed(&base, &port_changed));

        let mut profile_changed = base.clone();
        profile_changed.active_profile_id = Some("prof-test".to_string());
        assert!(runtime_config_changed(&base, &profile_changed));

        let mut protection_changed = base.clone();
        protection_changed.leak_protection_enabled = true;
        protection_changed.tun_enabled = true;
        assert!(runtime_config_changed(&base, &protection_changed));

        let mut strict_changed = base.clone();
        strict_changed.leak_protection_strict = true;
        assert!(runtime_config_changed(&base, &strict_changed));

        let mut dns_policy_changed = base.clone();
        dns_policy_changed.tun_dns_policy = "profile".to_string();
        assert!(runtime_config_changed(&base, &dns_policy_changed));

        let mut dns_servers_changed = base.clone();
        dns_servers_changed.tun_dns_nameservers = "tls://9.9.9.9".to_string();
        assert!(runtime_config_changed(&base, &dns_servers_changed));

        let mut log_level_changed = base.clone();
        log_level_changed.core_log_level = "debug".to_string();
        assert!(runtime_config_changed(&base, &log_level_changed));

        let mut find_process_changed = base.clone();
        find_process_changed.find_process_mode = "always".to_string();
        assert!(runtime_config_changed(&base, &find_process_changed));

        let mut filter_changed = base.clone();
        filter_changed.filter_info_nodes = false;
        assert!(runtime_config_changed(&base, &filter_changed));

        let mut blocklist_changed = base.clone();
        blocklist_changed.info_node_blocklist = vec!["test".to_string()];
        assert!(runtime_config_changed(&base, &blocklist_changed));

        let mut disabled_base = base.clone();
        disabled_base.filter_info_nodes = false;
        let mut disabled_next = disabled_base.clone();
        disabled_next.info_node_blocklist = vec!["test".to_string()];
        assert!(!runtime_config_changed(&disabled_base, &disabled_next));
    }

    #[tokio::test]
    async fn changing_proxy_mode_does_not_deadlock_settings_lock() {
        use crate::core::manager::CoreManager;
        use crate::core::paths::AppPaths;
        use std::time::Duration;

        let root = std::env::temp_dir().join(format!(
            "vanta-proxy-mode-lock-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let manager = CoreManager::new(paths);

        let status = tokio::time::timeout(
            Duration::from_secs(5),
            persist_proxy_mode(&manager, "global"),
        )
        .await
        .expect("persist_proxy_mode deadlocked while re-acquiring the settings lock")
        .expect("persisting the proxy mode should succeed");

        assert_eq!(status.desired_mode, "global");
        assert_eq!(manager.settings.lock().await.mode, "global");

        super::restore_proxy_mode(&manager, "rule")
            .await
            .expect("restoring the previous proxy mode should succeed");
        assert_eq!(manager.settings.lock().await.mode, "rule");
        match crate::core::profile_store::load_settings_outcome(&manager.paths) {
            crate::core::storage::LoadOutcome::Ok(saved) => assert_eq!(saved.mode, "rule"),
            other => panic!("expected saved settings, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rule_preflight_reports_own_match_and_shadowing_rule() {
        let raw = "proxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN-KEYWORD,example,DIRECT\n  - MATCH,PROXY\n";
        let shadow = Rule {
            id: "rule-shadow01".into(),
            condition: "DOMAIN-KEYWORD,example".into(),
            target: TargetRef::Builtin {
                name: "DIRECT".into(),
            },
            modifiers: vec![],
            enabled: true,
            note: None,
        };
        let own = Rule {
            id: "rule-own00001".into(),
            condition: "DOMAIN-SUFFIX,www.example.com".into(),
            target: TargetRef::MainGroup,
            modifiers: vec![],
            enabled: true,
            note: None,
        };
        let current = OverrideFileV2 {
            rules: vec![shadow.clone()],
            ..OverrideFileV2::default()
        };
        let settings = AppSettings::default();
        let composed = composed_from(raw);
        let test_root =
            std::env::temp_dir().join(format!("vanta-preflight-{}", uuid::Uuid::new_v4().simple()));
        let paths = crate::core::paths::AppPaths::resolve(test_root.clone()).unwrap();
        let sources = crate::core::sources::SourcesFile::default();

        // The candidate rule alone wins over the profile's MATCH fallback.
        let alone = evaluate_rule_preflight(
            Some(&composed),
            &settings,
            &OverrideFileV2::default(),
            &own,
            vec![own.clone()],
            "www.example.com",
            &sources,
            &paths,
        )
        .unwrap();
        assert_eq!(
            alone.own.matched.as_ref().map(|m| m.rule_id.as_str()),
            Some("custom:rule-own00001")
        );

        // Inside the real draft an earlier custom rule wins instead.
        let paired = evaluate_rule_preflight(
            Some(&composed),
            &settings,
            &current,
            &own,
            vec![shadow, own.clone()],
            "www.example.com",
            &sources,
            &paths,
        )
        .unwrap();
        assert_eq!(
            paired.own.matched.as_ref().map(|m| m.rule_id.as_str()),
            Some("custom:rule-own00001")
        );
        let full = paired.full.matched.expect("shadowing rule should match");
        assert_eq!(full.rule_id, "custom:rule-shadow01");
        assert_eq!(full.source, RuleSource::Custom);
        let _ = std::fs::remove_dir_all(test_root);
    }

    #[test]
    fn appends_source_policy_warnings_and_deduplicates() {
        use super::append_source_policy_warnings;
        use crate::core::models::{DiagnosticSeverity, LocalizedDiagnostic};
        use crate::core::policy::diagnostics;

        let source_diag = diagnostics::warning(
            diagnostics::SOURCE_DIALER_PROXY_CYCLE,
            diagnostics::source_owner("p1"),
            Some("dialerProxy"),
            diagnostics::params(&[("cycle", "A -> B -> A".to_string())]),
        );
        let policy_diag = diagnostics::warning(
            diagnostics::POLICY_UNUSED,
            diagnostics::policy_owner("pol-12345678"),
            None,
            diagnostics::params(&[]),
        );
        let mut compose = crate::core::models::ComposeDiagnostics::default();
        compose.warnings.push(LocalizedDiagnostic {
            code: source_diag.code.clone(),
            severity: DiagnosticSeverity::Warning,
            owner: source_diag.owner.clone(),
            field: source_diag.field.clone(),
            params: source_diag.params.clone(),
            message: "existing".to_string(),
        });

        append_source_policy_warnings(&mut compose, vec![source_diag.clone(), policy_diag]);
        assert_eq!(compose.warnings.len(), 1);

        let mut empty = crate::core::models::ComposeDiagnostics::default();
        append_source_policy_warnings(&mut empty, vec![source_diag]);
        assert_eq!(empty.warnings.len(), 1);
        assert_eq!(
            empty.warnings[0].code,
            diagnostics::SOURCE_DIALER_PROXY_CYCLE
        );
    }

    #[test]
    fn profile_yaml_view_redacts_remote_profiles_but_keeps_local_editable() {
        use super::profile_yaml_for_view;
        use crate::core::models::{ProfileFetchMode, ProfileMeta};
        use crate::core::paths::AppPaths;
        use crate::core::profile_store;
        use std::collections::BTreeMap;

        let root = std::env::temp_dir().join(format!(
            "vanta-profile-view-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let paths = AppPaths::resolve(root.clone()).unwrap();
        let raw = "proxies:\n  - { name: HK, type: ss, server: 192.0.2.1, password: secret }\nrules:\n  - MATCH,DIRECT\n";
        profile_store::write_profile_yaml(&paths, "prof-remote", raw).unwrap();
        profile_store::write_profile_yaml(&paths, "prof-local", raw).unwrap();
        let meta = |id: &str, kind: &str| ProfileMeta {
            id: id.to_string(),
            name: id.to_string(),
            url: (kind == "remote").then(|| "https://example.com/sub".to_string()),
            headers: BTreeMap::new(),
            fetch_mode: ProfileFetchMode::Auto,
            profile_type: kind.to_string(),
            updated_at: 0,
            used_bytes: 0,
            total_bytes: 0,
            expire_at: None,
            node_count: 0,
            rule_count: 0,
            has_previous_version: false,
        };
        profile_store::save_profiles(
            &paths,
            &[meta("prof-remote", "remote"), meta("prof-local", "local")],
        )
        .unwrap();

        let remote_view = profile_yaml_for_view(&paths, "prof-remote").unwrap();
        assert!(!remote_view.contains("password"));
        assert!(!remote_view.contains("192.0.2.1"));
        assert!(remote_view.contains("HK"));
        let local_view = profile_yaml_for_view(&paths, "prof-local").unwrap();
        assert_eq!(local_view, raw);
        assert!(profile_yaml_for_view(&paths, "missing").is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn profile_list_redaction_hides_tokens_and_headers() {
        use super::{redact_profile_meta, redact_profile_url_for_list};
        use crate::core::models::{ProfileFetchMode, ProfileMeta};
        use std::collections::BTreeMap;

        assert_eq!(
            redact_profile_url_for_list(
                "https://user:pass@sub.example.com:8443/api/secret?token=supersecret"
            )
            .as_deref(),
            Some("https://sub.example.com:8443")
        );
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_string(), "Bearer secret".to_string());
        let meta = ProfileMeta {
            id: "prof-1".to_string(),
            name: "Remote".to_string(),
            url: Some("https://example.com/sub?token=secret".to_string()),
            headers,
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
        let redacted = redact_profile_meta(meta);
        assert_eq!(redacted.url.as_deref(), Some("https://example.com"));
        assert!(redacted.headers.is_empty());
    }

    #[test]
    fn filter_lan_interfaces_excludes_virtual_and_non_lan_ipv4() {
        use super::filter_lan_interfaces;
        use std::net::IpAddr;

        let raw = vec![
            ("lo0".to_string(), "127.0.0.1".parse::<IpAddr>().unwrap()),
            ("utun3".to_string(), "198.18.0.1".parse::<IpAddr>().unwrap()),
            (
                "awdl0".to_string(),
                "192.168.1.99".parse::<IpAddr>().unwrap(),
            ),
            (
                "llw0".to_string(),
                "192.168.1.98".parse::<IpAddr>().unwrap(),
            ),
            (
                "bridge100".to_string(),
                "192.168.64.1".parse::<IpAddr>().unwrap(),
            ),
            ("en0".to_string(), "169.254.1.2".parse::<IpAddr>().unwrap()),
            ("en0".to_string(), "2001:db8::1".parse::<IpAddr>().unwrap()),
            ("en1".to_string(), "10.0.0.12".parse::<IpAddr>().unwrap()),
            ("en0".to_string(), "192.168.1.20".parse::<IpAddr>().unwrap()),
            ("en0".to_string(), "192.168.1.20".parse::<IpAddr>().unwrap()),
            ("eth0".to_string(), "203.0.113.5".parse::<IpAddr>().unwrap()),
        ];
        let result = filter_lan_interfaces(raw);
        let pairs: Vec<(&str, &str)> = result
            .iter()
            .map(|item| (item.interface.as_str(), item.ip.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("en0", "192.168.1.20"),
                ("en1", "10.0.0.12"),
                ("eth0", "203.0.113.5"),
            ]
        );
    }
}
