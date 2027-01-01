use crate::core::app_updater;
use crate::core::core_updater;
use crate::core::interval::is_interval_due;
use crate::core::manager::CoreManager;
use crate::core::profile_store;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

/// Fixed scheduler poll cadence; individual jobs use their own configured intervals.
const TICK_INTERVAL_SECS: u64 = 60;
/// Backoff window after a failed background job so broken endpoints are not retried every minute.
const FAILURE_BACKOFF_MS: i64 = 30 * 60 * 1000;

fn backoff_elapsed(failed_at: Option<i64>, now: i64) -> bool {
    failed_at
        .map(|at| now.saturating_sub(at) >= FAILURE_BACKOFF_MS)
        .unwrap_or(true)
}

fn background_error_payload(source: &str, message: &str) -> serde_json::Value {
    serde_json::json!({ "source": source, "message": message })
}

fn emit_background_error(app: &AppHandle, source: &str, message: impl AsRef<str>) {
    let _ = app.emit(
        "background-error",
        background_error_payload(source, message.as_ref()),
    );
}

/// A profile refreshed while active is reloaded by the manager under its own
/// validation/rollback transaction. Only a profile that became active after
/// the reload flag was chosen needs one scheduler-side reload.
fn needs_post_loop_reload(reload_requested: bool, is_active_at_commit: bool) -> bool {
    is_active_at_commit && !reload_requested
}

/// Periodic background scheduler coordinating TUN service recovery, Geo database
/// updates, Mihomo core updates, desktop app update checks, backup auto-uploads
/// (all configured channels), and remote profile refreshes.
pub fn spawn_background_scheduler(app: AppHandle, core: Arc<CoreManager>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(TICK_INTERVAL_SECS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Skip the immediate first tick so startup is not crowded with background requests.
        ticker.tick().await;
        let mut failed_at: HashMap<String, i64> = HashMap::new();
        let mut remote_failed_at: HashMap<String, i64> = HashMap::new();
        let mut geodata_failed_at: Option<i64> = None;
        let mut core_failed_at: Option<i64> = None;
        let mut app_update_failed_at: Option<i64> = None;
        let mut backup_failed_at: Option<i64> = None;
        let mut tun_recover_failed_at: Option<i64> = None;
        let mut last_health_sample_at: i64 = 0;
        let health_sampling = Arc::new(AtomicBool::new(false));

        loop {
            ticker.tick().await;
            core.maybe_record_stable_success().await;

            if core.is_safe_mode().await {
                continue;
            }
            let settings = core.settings.lock().await.clone();
            let now = Utc::now().timestamp_millis();

            let sample_interval_min = if settings.auto_failover_enabled {
                crate::core::node_health::FAILOVER_SAMPLE_INTERVAL_MIN
            } else {
                settings.auto_test_interval_min
            };
            if sample_interval_min > 0
                && core.status().await.core_running
                && now.saturating_sub(last_health_sample_at)
                    >= i64::from(sample_interval_min) * 60_000
                && !health_sampling.swap(true, Ordering::Relaxed)
            {
                last_health_sample_at = now;
                let core_clone = Arc::clone(&core);
                let app_clone = app.clone();
                let flag = Arc::clone(&health_sampling);
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = crate::core::node_health::sample_and_maybe_failover(
                        &core_clone,
                        Some(&app_clone),
                    )
                    .await
                    {
                        eprintln!("[vanta] node health sampling failed: {err}");
                        core_clone.logs.record(
                            "warning",
                            "health",
                            &format!("node health sampling failed: {err}"),
                        );
                    }
                    flag.store(false, Ordering::Relaxed);
                });
            }

            // Recover a crashed TUN service core while the app is hidden in the tray,
            // unless the user explicitly stopped the core.
            if crate::platform::service::is_supported()
                && settings.tun_enabled
                && !core.is_user_stopped()
                && core.tun_fallback_reason().await.is_none()
                && backoff_elapsed(tun_recover_failed_at, now)
            {
                let running = tokio::task::spawn_blocking(|| {
                    let (available, core_running, version) = crate::platform::service::probe();
                    // Only treat the core as healthy when the daemon speaks our
                    // protocol; an outdated daemon must go through `start` so
                    // the compatibility check surfaces the reinstall prompt.
                    core_running
                        && crate::platform::service::protocol_compatible(
                            available,
                            version.as_deref(),
                        )
                })
                .await
                .unwrap_or(false);
                if !running {
                    match core.start_auto(&app).await {
                        Ok(snapshot) => {
                            tun_recover_failed_at = None;
                            let _ = app.emit("runtime-status-changed", &snapshot);
                        }
                        Err(err) => {
                            tun_recover_failed_at = Some(now);
                            eprintln!("[vanta] 自动恢复 TUN 内核失败: {err}");
                            core.logs.record(
                                "error",
                                "service",
                                &format!("tun recovery failed: {err}"),
                            );
                            emit_background_error(&app, "tun-recovery", &err);
                        }
                    }
                } else {
                    tun_recover_failed_at = None;
                }
            }

            if core.geodata_update_due(now).await
                && backoff_elapsed(geodata_failed_at, now)
                && core.status().await.core_running
            {
                match core.update_geodata_auto(&app).await {
                    Ok(_) => geodata_failed_at = None,
                    Err(err) => {
                        geodata_failed_at = Some(now);
                        eprintln!("[vanta] 自动更新 Geo 数据失败: {err}");
                        core.logs.record(
                            "error",
                            "app",
                            &format!("geodata auto update failed: {err}"),
                        );
                        emit_background_error(&app, "geodata", &err);
                    }
                }
            }

            if settings.core_auto_update && settings.core_update_interval_hours > 0 {
                let state = core_updater::load_state(&core.paths.root);
                let due = is_interval_due(
                    state.last_checked_at,
                    settings.core_update_interval_hours,
                    now,
                );
                if due && backoff_elapsed(core_failed_at, now) {
                    // Under TUN the running core is the root-owned service copy, so
                    // installing an update needs an administrator prompt. Background
                    // updates only refresh the "update available" state there and
                    // leave the privileged step to an explicit click.
                    let result = if core.service_core_sync_required().await {
                        core.check_core_update().await
                    } else {
                        core.update_core(&app).await
                    };
                    match result {
                        Ok(status) => {
                            core_failed_at = None;
                            let _ = app.emit("core-update-status", &status);
                        }
                        Err(err) => {
                            core_failed_at = Some(now);
                            eprintln!("[vanta] 自动更新 Mihomo 内核失败: {err}");
                            emit_background_error(&app, "core-update", &err);
                        }
                    }
                }
            }

            if settings.app_auto_check && settings.app_auto_check_interval_hours > 0 {
                let state = app_updater::load_state(&core.paths.root);
                let due = is_interval_due(
                    state.last_checked_at,
                    settings.app_auto_check_interval_hours,
                    now,
                );
                if due && backoff_elapsed(app_update_failed_at, now) {
                    match core.check_app_update(&app).await {
                        Ok(status) => {
                            app_update_failed_at = None;
                            let _ = app.emit("app-update-status", &status);
                        }
                        Err(err) => {
                            app_update_failed_at = Some(now);
                            eprintln!("[vanta] 自动检查应用更新失败: {err}");
                            emit_background_error(&app, "app-update", &err);
                        }
                    }
                }
            }

            // Backup auto-upload. Only uploads; never restores or deletes other devices' snapshots.
            let backup_config = core.backup.lock().await.clone();
            if backup_config.auto_backup
                && crate::core::backup::config::is_configured(&backup_config)
                && is_interval_due(
                    backup_config.last_backup_at,
                    backup_config.interval_hours,
                    now,
                )
                && backoff_elapsed(backup_failed_at, now)
            {
                let mut alert_error: Option<String> = None;
                match crate::core::backup::service::backup_now(&core, None, None).await {
                    Ok(result) if result.failed_channels.is_empty() => {
                        backup_failed_at = None;
                    }
                    Ok(result) => {
                        backup_failed_at = Some(now);
                        for failure in &result.failed_channels {
                            eprintln!(
                                "[vanta] 自动备份部分渠道失败 ({}): {}",
                                failure.channel_id, failure.error
                            );
                        }
                        alert_error = Some(
                            result
                                .failed_channels
                                .iter()
                                .map(|failure| failure.error.clone())
                                .collect::<Vec<_>>()
                                .join("; "),
                        );
                    }
                    Err(err) => {
                        backup_failed_at = Some(now);
                        eprintln!("[vanta] 自动备份失败: {err}");
                        let mut guard = core.backup.lock().await;
                        guard.last_error = Some(err.clone());
                        let _ = crate::core::backup::config::save_config(&core.paths, &mut guard);
                        alert_error = Some(err);
                    }
                }
                if let Some(error) = alert_error {
                    let _ = app.emit("backup-failed", error);
                }
                let view = {
                    let guard = core.backup.lock().await;
                    crate::core::backup::config::to_view(&guard)
                };
                let _ = app.emit("backup-status-changed", &view);
            }

            // Evaluate quota/expiry alerts every tick, independent of whether any
            // profile was refreshed this tick (expiry is time-based).
            crate::core::alerts::check_and_notify_profile_alerts(&app, &core.paths);

            if settings.remote_rules_auto_update && settings.remote_rules_update_interval_hours > 0
            {
                let sources = core.sources.lock().await.clone();
                for source in sources.sources.iter().filter(|source| source.enabled) {
                    let effective_interval = source
                        .sets
                        .iter()
                        .filter(|set| set.enabled)
                        .map(|set| {
                            set.interval_hours
                                .unwrap_or(settings.remote_rules_update_interval_hours)
                        })
                        .min()
                        .unwrap_or(settings.remote_rules_update_interval_hours);
                    if !crate::core::sources::interval_due(
                        source.last_success_at,
                        effective_interval,
                        now,
                    ) {
                        continue;
                    }
                    if !backoff_elapsed(remote_failed_at.get(&source.id).copied(), now) {
                        continue;
                    }
                    match crate::commands::remote::update_remote_source_inner(
                        &app, &core, &source.id, None,
                    )
                    .await
                    {
                        Ok(_) => {
                            remote_failed_at.remove(&source.id);
                        }
                        Err(err) => {
                            remote_failed_at.insert(source.id.clone(), now);
                            eprintln!("[vanta] 自动更新远程规则包「{}」失败: {err}", source.name);
                            emit_background_error(
                                &app,
                                "remote-rules",
                                format!("{}: {err}", source.name),
                            );
                        }
                    }
                }
            }

            if !settings.auto_update_profiles || settings.profile_update_interval_hours == 0 {
                continue;
            }

            let profiles = profile_store::load_profiles(&core.paths);
            let mut updated_any = false;
            let mut reload_after_loop: Vec<String> = Vec::new();

            for profile in profiles
                .iter()
                .filter(|p| p.profile_type == "remote" && p.url.is_some())
            {
                if !is_interval_due(
                    profile.updated_at,
                    settings.profile_update_interval_hours,
                    now,
                ) {
                    continue;
                }
                if !backoff_elapsed(failed_at.get(&profile.id).copied(), now) {
                    continue;
                }

                // Active profiles are validated + reloaded (and rolled back on
                // failure) inside the manager's state transaction.
                let reload_if_active = settings.composition.contains(&profile.id);
                let refresh_result = core
                    .refresh_remote_profile_validated(
                        &app,
                        &profile.id,
                        &profile.name,
                        reload_if_active,
                    )
                    .await;
                match refresh_result {
                    Ok((is_active, _)) => {
                        failed_at.remove(&profile.id);
                        updated_any = true;
                        if needs_post_loop_reload(reload_if_active, is_active) {
                            reload_after_loop.push(profile.name.clone());
                        }
                    }
                    Err(err) => {
                        failed_at.insert(profile.id.clone(), now);
                        eprintln!("[vanta] 自动更新订阅「{}」失败: {err}", profile.name);
                        // With reload_if_active=true the manager deliberately
                        // does not emit the blocked event itself.
                        if reload_if_active {
                            let _ = app.emit(
                                "profile-refresh-blocked",
                                format!("{}: {err}", profile.name),
                            );
                        }
                        emit_background_error(
                            &app,
                            "profile-refresh",
                            format!("{}: {err}", profile.name),
                        );
                    }
                }
            }

            // Rare race: the profile became active after we passed
            // reload_if_active=false to the manager. Reload it once here (not
            // the profiles the manager already reloaded).
            if !reload_after_loop.is_empty() {
                let _apply = core.settings_apply_lock.lock().await;
                let _state = core.state_lock.lock().await;
                if let Err(err) = core.reload_or_start(&app).await {
                    eprintln!("[vanta] 自动更新订阅后重载内核失败: {err}");
                    let names = reload_after_loop.join(", ");
                    let _ = app.emit("profile-refresh-blocked", format!("{names}: {err}"));
                    emit_background_error(&app, "profile-reload", &err);
                }
            }

            if updated_any {
                let _ = app.emit("profiles-updated", ());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_profile_refresh_uses_manager_reload_and_never_double_reloads() {
        assert!(!needs_post_loop_reload(true, true));
        assert!(!needs_post_loop_reload(true, false));
        assert!(needs_post_loop_reload(false, true));
        assert!(!needs_post_loop_reload(false, false));
    }

    #[test]
    fn background_error_event_has_stable_source_message_contract() {
        let payload = background_error_payload("geodata", "download failed");
        assert_eq!(payload["source"], "geodata");
        assert_eq!(payload["message"], "download failed");
        assert_eq!(payload.as_object().map(|map| map.len()), Some(2));
    }
}
