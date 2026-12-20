pub mod backup;
pub mod mihomo;

use crate::core::composer::{ComposeOutput, ComposedTopology};
use crate::core::config_engine::{
    build_rule_plan_from_compiled, build_rule_plan_from_composed, count_yaml_entities,
    merge_config_yaml_with_plan,
};
use crate::core::logging::LogPolicy;
use crate::core::manager::CoreManager;
use crate::core::models::{
    AppMeta, AppSettings, AppSettingsView, AppUpdateStatus, ApplyOverridesResult,
    ApplyRuntimeError, CompiledPolicySummary, ComposeDiagnostics, CompositionSource,
    CompositionSourceMode, CoreUpdateStatus, GeodataStatus, LeakCheckReport, LeakProtectionStatus,
    LocalizedDiagnostic, LogExport, LogRecord, OverrideFileV2, OverridesUpdatedEvent,
    PolicyWorkspace, ProfileComposition, ProfileMeta, Rule, RuleSource, RuleTestPair,
    RuleTestResult, RuleWorkspace, RuntimeStatus, SettingsPatch, TrafficQuarters, TrafficStats,
    UiState, UiStatePatch,
};
use crate::core::policy;
use crate::core::profile_store;
use crate::core::traffic_stats;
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
        version: env!("CARGO_PKG_VERSION").to_string(),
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

async fn macos_service_ready() -> bool {
    tokio::task::spawn_blocking(service_ready_blocking)
        .await
        .unwrap_or(false)
}

/// Ensure the macOS privileged service is installed, running and responsive.
/// When it is missing or stale, install/refresh it on demand (which triggers the
/// system authorization prompt) so enabling TUN / leak protection is one click.
async fn ensure_macos_service(core: &CoreManager, feature_label: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err(t!(
            "commands.serviceModeUnsupportedFeature",
            feature_label = feature_label
        ));
    }
    // Reinstall when the service is missing/stale or still runs an older core.
    if macos_service_ready().await && !core.service_core_outdated().await {
        return Ok(());
    }
    core.install_service_verified().await?;
    if !macos_service_ready().await {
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
) -> Result<Option<crate::core::composer::ComposeOutput>, String> {
    core.compose_current(settings)
}

async fn auto_activate_if_empty(
    app: &AppHandle,
    core: &CoreManager,
    profile_id: &str,
) -> Result<(), String> {
    let should_activate = {
        let mut guard = core.settings.lock().await;
        if guard.composition.is_empty() {
            guard.set_composition(ProfileComposition {
                sources: vec![CompositionSource {
                    profile_id: profile_id.to_string(),
                    mode: CompositionSourceMode::Full,
                }],
            });
            profile_store::save_settings(&core.paths, &guard)?;
            true
        } else {
            false
        }
    };
    if should_activate {
        let _ = core.reload_or_start(app).await;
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
        ensure_macos_service(core.inner(), &t!("commands.leakProtection")).await?;
    }

    let previous = {
        let mut guard = core.settings.lock().await;
        let previous = guard.clone();
        let changed = if enabled {
            let changed = !guard.leak_protection_enabled || !guard.tun_enabled;
            guard.leak_protection_enabled = true;
            guard.tun_enabled = true;
            changed
        } else if guard.leak_protection_enabled {
            guard.leak_protection_enabled = false;
            true
        } else {
            false
        };
        if !changed {
            None
        } else if let Err(err) = profile_store::save_settings(&core.paths, &guard) {
            *guard = previous;
            return Err(err);
        } else {
            Some(previous)
        }
    };

    let Some(previous) = previous else {
        return Ok(core.status().await);
    };

    match core.start(&app).await {
        Ok(snapshot) => Ok(snapshot),
        Err(err) => {
            // Never leave the persisted switch claiming protection when the core
            // rejected the protective configuration.
            {
                let mut guard = core.settings.lock().await;
                *guard = previous;
                let _ = profile_store::save_settings(&core.paths, &guard);
            }
            let _ = core.start(&app).await;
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
    let previous = {
        let mut guard = core.settings.lock().await;
        if !guard.leak_protection_enabled {
            return Err(t!("commands.leakProtectionRequiredForStrict"));
        }
        if guard.leak_protection_strict == strict {
            None
        } else {
            let previous = guard.clone();
            guard.leak_protection_strict = strict;
            if let Err(err) = profile_store::save_settings(&core.paths, &guard) {
                *guard = previous;
                return Err(err);
            }
            Some(previous)
        }
    };

    let Some(previous) = previous else {
        return Ok(core.status().await);
    };

    match core.reload_or_start(&app).await {
        Ok(snapshot) => Ok(snapshot),
        Err(err) => {
            {
                let mut guard = core.settings.lock().await;
                *guard = previous;
                let _ = profile_store::save_settings(&core.paths, &guard);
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
pub async fn get_app_update_status(core: State<'_, SharedCore>) -> Result<AppUpdateStatus, String> {
    Ok(core.app_update_status().await)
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
    core.start(&app).await
}

#[tauri::command]
pub async fn stop_core(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    core.mark_user_stopped(true);
    core.stop().await;
    Ok(core.publish_status(&app).await)
}

#[tauri::command]
pub async fn restart_core(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    core.start(&app).await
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
    let composed = compose_active_yaml(&core, &settings)?;
    let dns = crate::core::effective_config::preview(composed.as_ref(), &settings, &overrides)?;
    let protection = crate::core::leak_protection::status(&core).await;
    Ok(ProtectionOverview { dns, protection })
}

pub(crate) async fn apply_settings_patch(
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
    let composed = compose_active_yaml(&core, &settings)?;
    crate::core::effective_config::preview_full(composed.as_ref(), &settings, &overrides)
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
    let endpoint_changed =
        previous.mixed_port != next.mixed_port || previous.bypass_list != next.bypass_list;
    // The only same-state change that needs an OS write is refreshing an active
    // proxy endpoint (e.g. mixed port or bypass list changed).
    if previous.system_proxy == next.system_proxy && (!next.system_proxy || !endpoint_changed) {
        return Ok(());
    }

    let mut manager = core.system_proxy.lock().await;
    // When turning off, `apply(false, ...)` only undoes what Vanta applied and
    // leaves proxies owned by other apps intact.
    manager.apply(next.system_proxy, next.mixed_port, &next.bypass_list)?;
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
    apply_system_proxy_transition(core, previous, next).await?;

    core.invalidate_observed_caches().await;

    // The privileged helper reads rotation settings when it starts Mihomo.
    // In TUN mode restart only the core so the helper picks up the new policy.
    if log_policy_changed && next.tun_enabled && core.status().await.core_running {
        core.start(app).await
    } else if runtime_changed {
        core.reload_or_start(app).await
    } else {
        Ok(core.publish_status(app).await)
    }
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

#[tauri::command]
pub async fn set_proxy_mode(
    app: AppHandle,
    core: State<'_, SharedCore>,
    mode: String,
) -> Result<RuntimeStatus, String> {
    set_proxy_mode_inner(&app, core.inner(), &mode).await
}

/// Re-check runtime side effects after sleep/wake or window resume.
/// Re-applies the OS proxy if Vanta owns it but the OS dropped it.
#[tauri::command]
pub async fn reconcile_runtime(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<RuntimeStatus, String> {
    core.invalidate_observed_caches().await;
    let settings = core.settings.lock().await.clone();
    let mut status = core.status().await;
    // Recover a TUN service core that died while the app was hidden/asleep,
    // but never fight an explicit user stop.
    if !status.core_running
        && settings.tun_enabled
        && !core.is_user_stopped()
        && status.service_installed
    {
        if let Ok(next) = core.start(&app).await {
            status = next;
        }
    }
    if status.core_running && settings.system_proxy {
        let mut manager = core.system_proxy.lock().await;
        let owned = manager.is_endpoint_owned();
        if owned && !status.system_proxy {
            manager.apply(true, settings.mixed_port, &settings.bypass_list)?;
            drop(manager);
            core.invalidate_observed_caches().await;
        }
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
    let already_desired = core.settings.lock().await.system_proxy == enabled;
    if !already_desired {
        let patch = SettingsPatch {
            system_proxy: Some(enabled),
            ..SettingsPatch::default()
        };
        return apply_settings_patch(app, core, patch).await;
    }

    let settings = core.settings.lock().await.clone();
    core.system_proxy
        .lock()
        .await
        .apply(enabled, settings.mixed_port, &settings.bypass_list)?;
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
        ensure_macos_service(core, &t!("common.tunInterface")).await?;
    }

    let (prev_tun, prev_leak_protection) = {
        let mut guard = core.settings.lock().await;
        let prev_tun = guard.tun_enabled;
        let prev_leak_protection = guard.leak_protection_enabled;
        guard.tun_enabled = enabled;
        if !enabled {
            // Plain TUN off also exits automatic leak protection.
            guard.leak_protection_enabled = false;
        }
        if let Err(err) = profile_store::save_settings(&core.paths, &guard) {
            guard.tun_enabled = prev_tun;
            guard.leak_protection_enabled = prev_leak_protection;
            return Err(err);
        }
        (prev_tun, prev_leak_protection)
    };

    // Switching between user-mode sidecar and root service-mode requires a clean restart
    match core.start(app).await {
        Ok(snapshot) => Ok(snapshot),
        Err(err) => {
            {
                let mut guard = core.settings.lock().await;
                guard.tun_enabled = prev_tun;
                guard.leak_protection_enabled = prev_leak_protection;
                let _ = profile_store::save_settings(&core.paths, &guard);
            }
            // A failed start may already have stopped the previous sidecar.
            // Re-apply the last good settings so a rejected TUN toggle cannot
            // leave the user with no core and an unchanged UI.
            if let Err(restore_err) = core.start(app).await {
                eprintln!("[vanta] failed to restore core after TUN toggle: {restore_err}");
                core.publish_status(app).await;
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
    // Run the privileged removal first so cancelling the authorization prompt
    // leaves settings, the installed service, and the running core untouched.
    tokio::task::spawn_blocking(service::uninstall_service)
        .await
        .map_err(|e| t!("commands.uninstallServiceTaskFailed", e = e))??;

    let was_tun = {
        let mut guard = core.settings.lock().await;
        let prev = guard.tun_enabled || guard.leak_protection_enabled;
        if prev {
            guard.tun_enabled = false;
            guard.leak_protection_enabled = false;
            let _ = profile_store::save_settings(&core.paths, &guard);
        }
        prev
    };

    core.stop().await;
    core.invalidate_service_core_cache().await;

    let st = core.status().await;
    if st.binary_found && was_tun {
        return core.start(&app).await;
    }

    crate::core::tray::sync_tray_menu(&app, &st);
    let _ = app.emit("runtime-status-changed", &st);
    Ok(st)
}

// ---------- Profiles ----------

#[tauri::command]
pub async fn list_profiles(core: State<'_, SharedCore>) -> Result<Vec<ProfileMeta>, String> {
    Ok(profile_store::load_profiles(&core.paths))
}

#[tauri::command]
pub async fn import_profile_url(
    app: AppHandle,
    core: State<'_, SharedCore>,
    url: String,
    name: Option<String>,
    headers: Option<std::collections::BTreeMap<String, String>>,
) -> Result<ProfileMeta, String> {
    let _state = core.state_lock.lock().await;
    let meta =
        profile_store::import_remote_profile(&core.paths, url, name, headers.unwrap_or_default())
            .await?;
    core.invalidate_compose_cache();
    auto_activate_if_empty(&app, core.inner(), &meta.id).await?;
    Ok(meta)
}

#[tauri::command]
pub async fn import_profile_local(
    app: AppHandle,
    core: State<'_, SharedCore>,
    name: String,
    yaml: String,
) -> Result<ProfileMeta, String> {
    let _state = core.state_lock.lock().await;
    let meta = profile_store::import_local_profile(&core.paths, name, yaml)?;
    core.invalidate_compose_cache();
    auto_activate_if_empty(&app, core.inner(), &meta.id).await?;
    Ok(meta)
}

#[tauri::command]
pub async fn refresh_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<ProfileMeta, String> {
    let _state = core.state_lock.lock().await;
    let previous_yaml = profile_store::read_profile_yaml(&core.paths, &id).ok();
    let previous_meta = profile_store::load_profiles(&core.paths)
        .into_iter()
        .find(|profile| profile.id == id);
    let updated = profile_store::refresh_remote_profile(&core.paths, &id).await?;
    core.invalidate_compose_cache();
    let is_active = core.settings.lock().await.composition.contains(&id);
    if is_active {
        if let Err(err) = core.reload_or_start(&app).await {
            if let Some(previous) = previous_yaml {
                let _ = profile_store::write_profile_yaml(&core.paths, &id, &previous);
            }
            if let Some(previous) = previous_meta {
                let _ = profile_store::restore_profile_meta(&core.paths, &previous);
            }
            core.invalidate_compose_cache();
            return Err(err);
        }
    }
    Ok(updated)
}

#[tauri::command]
pub async fn get_composition_diagnostics(
    core: State<'_, SharedCore>,
) -> Result<ComposeDiagnostics, String> {
    let settings = core.settings.lock().await.clone();
    let composed = compose_active_yaml(&core, &settings)?;
    Ok(composed.map(|c| c.diagnostics).unwrap_or_default())
}

#[tauri::command]
pub async fn update_composition(
    app: AppHandle,
    core: State<'_, SharedCore>,
    composition: ProfileComposition,
) -> Result<RuntimeStatus, String> {
    let _state = core.state_lock.lock().await;
    let cleaned = composition.deduped();
    let profiles = profile_store::load_profiles(&core.paths);
    for source in &cleaned.sources {
        if !profiles.iter().any(|p| p.id == source.profile_id) {
            return Err(t!("commands.profileNotFound"));
        }
    }

    let prev_composition = {
        let mut settings_guard = core.settings.lock().await;
        let old = settings_guard.composition.clone();
        settings_guard.set_composition(cleaned);
        old
    };

    core.invalidate_compose_cache();
    match core.reload_or_start(&app).await {
        Ok(status) => {
            let guard = core.settings.lock().await;
            profile_store::save_settings(&core.paths, &guard)?;
            Ok(status)
        }
        Err(err) => {
            let mut settings_guard = core.settings.lock().await;
            settings_guard.set_composition(prev_composition);
            core.invalidate_compose_cache();
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn activate_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<RuntimeStatus, String> {
    let _state = core.state_lock.lock().await;
    let profiles = profile_store::load_profiles(&core.paths);
    if !profiles.iter().any(|p| p.id == id) {
        return Err(t!("commands.profileNotFound"));
    }
    let prev_composition = {
        let mut settings_guard = core.settings.lock().await;
        let old = settings_guard.composition.clone();
        settings_guard.set_composition(ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: id.clone(),
                mode: CompositionSourceMode::Full,
            }],
        });
        old
    };

    core.invalidate_compose_cache();
    match core.reload_or_start(&app).await {
        Ok(status) => {
            let guard = core.settings.lock().await;
            profile_store::save_settings(&core.paths, &guard)?;
            Ok(status)
        }
        Err(err) => {
            let mut settings_guard = core.settings.lock().await;
            settings_guard.set_composition(prev_composition);
            core.invalidate_compose_cache();
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn get_profile_yaml(core: State<'_, SharedCore>, id: String) -> Result<String, String> {
    profile_store::read_profile_yaml(&core.paths, &id)
}

#[tauri::command]
pub async fn save_profile_yaml(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    yaml: String,
) -> Result<ProfileMeta, String> {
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

    let backup = profile_store::read_profile_yaml(&core.paths, &id).ok();
    profile_store::write_profile_yaml(&core.paths, &id, &yaml)?;
    core.invalidate_compose_cache();

    let is_active = core.settings.lock().await.composition.contains(&id);
    if is_active {
        if let Err(err) = core.reload_or_start(&app).await {
            if let Some(prev) = backup {
                let _ = profile_store::write_profile_yaml(&core.paths, &id, &prev);
            }
            core.invalidate_compose_cache();
            return Err(err);
        }
    }

    let (node_count, rule_count) = count_yaml_entities(&yaml);
    profiles[idx].updated_at = Utc::now().timestamp_millis();
    profiles[idx].node_count = node_count;
    profiles[idx].rule_count = rule_count;
    let updated = profiles[idx].clone();
    profile_store::save_profiles(&core.paths, &profiles)?;
    Ok(updated)
}

#[tauri::command]
pub async fn delete_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<(), String> {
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
    if current_composition.contains(&id) {
        let mut next = current_composition;
        next.sources.retain(|source| source.profile_id != id);
        let candidate = core.compose_for(&next, &std::collections::HashMap::new())?;
        policy::compile_validated(candidate.as_ref().map(|c| &c.topology), &overrides)?;
    }

    profile_store::delete_profile(&core.paths, &id)?;

    let composition_changed = {
        let mut guard = core.settings.lock().await;
        if guard.composition.contains(&id) {
            let mut next = guard.composition.clone();
            next.sources.retain(|source| source.profile_id != id);
            guard.set_composition(next);
            profile_store::save_settings(&core.paths, &guard)?;
            true
        } else {
            false
        }
    };

    if composition_changed {
        core.invalidate_compose_cache();
        core.reload_or_start(&app).await?;
    } else {
        core.invalidate_compose_cache();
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
    profile_store::clone_profile_to_local(&core.paths, &id, name)
}

#[tauri::command]
pub async fn update_profile_meta(
    core: State<'_, SharedCore>,
    id: String,
    name: String,
    url: Option<String>,
    headers: Option<std::collections::BTreeMap<String, String>>,
) -> Result<ProfileMeta, String> {
    let _state = core.state_lock.lock().await;
    let updated = profile_store::update_profile_meta(&core.paths, &id, name, url, headers)?;
    core.invalidate_compose_cache();
    Ok(updated)
}

// ---------- Custom Policies & Rules (v2) ----------

#[tauri::command]
pub async fn get_policy_workspace(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<PolicyWorkspace, String> {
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
        core.compose_current_cached(&settings, true)?
            .map(|output| output.topology)
            .ok_or_else(|| t!("commands.buildTopologyFailed"))?
    };
    Ok(policy::build_workspace(
        &topology,
        &overrides,
        migration_report.as_deref(),
    ))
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
    let composed = compose_active_yaml(&core, &settings)?;
    let planned = build_rule_plan_from_composed(composed.as_ref(), &settings, &overrides)?;
    Ok(crate::core::rule_test::evaluate(&planned, &input))
}

/// Evaluate a candidate rule both on its own and inside the full draft list.
fn evaluate_rule_preflight(
    composed: Option<&ComposeOutput>,
    settings: &AppSettings,
    current: &OverrideFileV2,
    own: &Rule,
    draft: Vec<Rule>,
    input: &str,
) -> Result<RuleTestPair, String> {
    let plan_with = |rules: Vec<Rule>| {
        let overrides = OverrideFileV2 {
            rules,
            ..current.clone()
        };
        build_rule_plan_from_composed(composed, settings, &overrides)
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
    let composed = compose_active_yaml(&core, &settings)?;
    let draft = rules.unwrap_or_else(|| current.rules.clone());
    evaluate_rule_preflight(
        composed.as_ref(),
        &settings,
        &current,
        &own_rule,
        draft,
        &input,
    )
}

#[tauri::command]
pub async fn get_rule_workspace(core: State<'_, SharedCore>) -> Result<RuleWorkspace, String> {
    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let profiles = profile_store::load_profiles(&core.paths);
    let active_profiles: Vec<&ProfileMeta> = settings
        .composition
        .sources
        .iter()
        .filter_map(|source| profiles.iter().find(|p| p.id == source.profile_id))
        .collect();
    let composed = compose_active_yaml(&core, &settings)?;
    let compiled = policy::compile(composed.as_ref().map(|output| &output.topology), &overrides);
    let expected_rules = build_rule_plan_from_compiled(composed.as_ref(), &settings, &compiled);
    let subscription_rules = expected_rules
        .iter()
        .filter(|rule| rule.source == RuleSource::Subscription)
        .cloned()
        .collect();

    let primary = active_profiles.first().copied();
    let profile_updated_at = active_profiles
        .iter()
        .map(|profile| profile.updated_at)
        .max()
        .unwrap_or(0);

    Ok(RuleWorkspace {
        profile_id: primary.map(|profile| profile.id.clone()),
        profile_name: primary.map(|profile| profile.name.clone()),
        profile_updated_at,
        subscription_rules,
        expected_rules,
    })
}

/// Authoritative v2 apply transaction:
/// 1. Serialize under `state_lock`
/// 2. Pure `policy::compile()` — any Error rejects immediately without disk writes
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
    let composed = core.compose_current_cached(&settings, false)?;
    let plan = policy::compile(composed.as_ref().map(|output| &output.topology), &draft);
    let localized = policy::diagnostics::localize_diagnostics(&plan.diagnostics);

    if plan.has_errors() {
        return Ok(rejected_apply_result(localized, plan.policies, None));
    }

    let synthesized = match merge_config_yaml_with_plan(composed.as_ref(), &settings, &plan) {
        Ok(yaml) => yaml,
        Err(err) => {
            return Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error("runtime-config-invalid", err)),
            ));
        }
    };

    if let Err(err) = core
        .validate_synthesized_yaml_with_mihomo(&synthesized)
        .await
    {
        return Ok(rejected_apply_result(
            localized,
            plan.policies,
            Some(apply_runtime_error("runtime-config-invalid", err)),
        ));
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
            match previous_persisted {
                Some(raw) => {
                    let _ = crate::core::storage::atomic_write_text(
                        &core.paths.overrides_file,
                        &raw,
                        false,
                    );
                }
                None => {
                    let _ = fs::remove_file(&core.paths.overrides_file);
                }
            }
            Ok(rejected_apply_result(
                localized,
                plan.policies,
                Some(apply_runtime_error("reload-failed", err)),
            ))
        }
    }
}

// ---------- Traffic statistics ----------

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

// ---------- Runtime logs ----------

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

#[cfg(test)]
mod tests {
    use super::{evaluate_rule_preflight, persist_proxy_mode, runtime_config_changed};
    use crate::core::composer::{compose_sources, ComposeOptions, SourceInput};
    use crate::core::models::{
        AppSettings, CompositionSourceMode, OverrideFileV2, Rule, RuleSource, TargetRef,
    };

    fn composed_from(raw: &str) -> crate::core::composer::ComposeOutput {
        compose_sources(
            &[SourceInput {
                profile_id: "p",
                label: "P",
                mode: CompositionSourceMode::Full,
                raw_yaml: raw,
            }],
            &ComposeOptions::default(),
        )
        .unwrap()
    }

    #[test]
    fn automation_toggles_do_not_require_reload() {
        let base = AppSettings::default();
        let mut next = base.clone();
        next.auto_test_on_startup = false;
        next.auto_test_on_enter = false;
        next.auto_test_interval_min = 0;
        next.auto_update_subscriptions = false;
        next.subscription_update_interval_hours = 24;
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

        // The candidate rule alone wins over the profile's MATCH fallback.
        let alone = evaluate_rule_preflight(
            Some(&composed),
            &settings,
            &OverrideFileV2::default(),
            &own,
            vec![own.clone()],
            "www.example.com",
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
        )
        .unwrap();
        assert_eq!(
            paired.own.matched.as_ref().map(|m| m.rule_id.as_str()),
            Some("custom:rule-own00001")
        );
        let full = paired.full.matched.expect("shadowing rule should match");
        assert_eq!(full.rule_id, "custom:rule-shadow01");
        assert_eq!(full.source, RuleSource::Custom);
    }
}
