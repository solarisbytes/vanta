use crate::core::app_updater;
use crate::core::core_updater;
use crate::core::interval::is_interval_due;
use crate::core::manager::CoreManager;
use crate::core::profile_store;
use chrono::Utc;
use std::collections::HashMap;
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
        let mut geodata_failed_at: Option<i64> = None;
        let mut core_failed_at: Option<i64> = None;
        let mut app_update_failed_at: Option<i64> = None;
        let mut backup_failed_at: Option<i64> = None;
        let mut tun_recover_failed_at: Option<i64> = None;

        loop {
            ticker.tick().await;

            let settings = core.settings.lock().await.clone();
            let now = Utc::now().timestamp_millis();

            // Recover a crashed TUN service core while the app is hidden in the tray,
            // unless the user explicitly stopped the core.
            if crate::platform::service::is_supported()
                && settings.tun_enabled
                && !core.is_user_stopped()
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
                    match core.start(&app).await {
                        Ok(snapshot) => {
                            tun_recover_failed_at = None;
                            let _ = app.emit("runtime-status-changed", &snapshot);
                        }
                        Err(err) => {
                            tun_recover_failed_at = Some(now);
                            eprintln!("[vanta] 自动恢复 TUN 内核失败: {err}");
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

            if !settings.auto_update_profiles || settings.profile_update_interval_hours == 0 {
                continue;
            }

            let profiles = profile_store::load_profiles(&core.paths);
            let mut updated_any = false;
            let mut active_updated = false;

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

                let refresh_result = core
                    .refresh_remote_profile_validated(&app, &profile.id, &profile.name, false)
                    .await;
                match refresh_result {
                    Ok((is_active, _)) => {
                        failed_at.remove(&profile.id);
                        updated_any = true;
                        if is_active {
                            active_updated = true;
                        }
                    }
                    Err(err) => {
                        failed_at.insert(profile.id.clone(), now);
                        eprintln!("[vanta] 自动更新订阅「{}」失败: {err}", profile.name);
                    }
                }
            }

            if !updated_any {
                continue;
            }

            if active_updated && core.status().await.core_running {
                let _state = core.state_lock.lock().await;
                if let Err(err) = core.reload_or_start(&app).await {
                    eprintln!("[vanta] 自动更新订阅后重载内核失败: {err}");
                }
            }

            let _ = app.emit("profiles-updated", ());
        }
    });
}
