mod commands;
mod core;
mod platform;
pub use core::config_engine::{is_remote_snapshot_provider_path, sanitize_runtime_yaml};
pub use core::geodata::GEODATA_FILES;
pub use core::i18n;
pub use core::logging;
pub use core::sources::{is_valid_source_id, sha256_hex};

use crate::core::manager::{CoreManager, ShutdownGate};
use crate::core::paths::AppPaths;
use std::sync::Arc;
use tauri::{Manager, RunEvent, WebviewWindowBuilder, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default();
    #[cfg(not(target_os = "macos"))]
    let app = app.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
        handle_deep_link_urls(app, argv.iter().map(String::as_str));
    }));
    let app = app
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            use tauri_plugin_deep_link::DeepLinkExt;

            let config_dir = app
                .path()
                .app_config_dir()
                .map_err(|e| format!("Failed to resolve app config dir: {e}"))?;
            let paths = AppPaths::resolve(config_dir)?;
            core::crash::install_panic_hook(paths.crash_log_file.clone());
            let core_manager = Arc::new(CoreManager::new(paths));
            let cleanup_root = core_manager.paths.root.clone();
            app.manage(core_manager.clone());
            app.manage(core::import::PendingDeepLinkSlot::default());
            app.manage(core::import::PendingNodeImportSlot::default());
            app.manage(core::shortcuts::ShortcutStateStore::default());

            if let Ok(settings) = core_manager.settings.try_lock() {
                core::shortcuts::sync_shortcuts(app.handle(), &settings.global_shortcuts);
            }

            if let Ok(Some(urls)) = app.deep_link().get_current() {
                handle_deep_link_urls(app.handle(), urls.iter().map(|u| u.as_str()));
            }
            let handle_for_deep_link = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                handle_deep_link_urls(
                    &handle_for_deep_link,
                    event.urls().iter().map(|u| u.as_str()),
                );
            });

            let ui_state = core_manager
                .ui_state
                .try_lock()
                .map(|s| s.clone())
                .unwrap_or_default();

            // Respect silent start setting or `--silent` launch argument, unless
            // the app was cold-started specifically to confirm a `clash://` link.
            let has_pending_deep_link = app
                .state::<core::import::PendingDeepLinkSlot>()
                .has_pending();
            let cli_silent = std::env::args().any(|a| a == "--silent");
            let cli_safe_mode = std::env::args().any(|a| a == "--safe-mode");
            let persisted_safe_mode =
                core::startup_guard::load_for_paths(&core_manager.paths).safe_mode;
            let safe_mode_start = cli_safe_mode || persisted_safe_mode;
            let silent_start = !has_pending_deep_link
                && !safe_mode_start
                && (cli_silent
                    || core_manager
                        .settings
                        .try_lock()
                        .map(|s| s.silent_start)
                        .unwrap_or(false));

            // Create the tray icon under Accessory (menu-bar agent) so its native
            // NSMenu can present reliably over fullscreen Spaces. When the main
            // window will be visible, switch to Regular before creating it so it
            // participates in normal Space management instead of floating over
            // fullscreen apps.
            core::tray::enter_tray_background_mode(app.handle());

            let tray_speed = core_manager
                .settings
                .try_lock()
                .map(|s| s.tray_speed)
                .unwrap_or(false);
            // Record the initial window visibility for background telemetry.
            core::window_state::set_main_window_active(!silent_start);
            if let Err(err) = core::tray::setup_tray(app.handle(), &ui_state.language, tray_speed) {
                eprintln!("[vanta] failed to initialize system tray: {err}");
            }
            if !silent_start {
                core::tray::enter_main_window_mode(app.handle());
            }

            // Create the main window from tauri.conf.json with first-frame UI state injected
            // so dark/light theme applies synchronously before React mounts (zero white flash).
            let ui_state_json = escape_json_for_inline_script(
                &serde_json::to_string(&ui_state).unwrap_or_else(|_| "{}".to_string()),
            );
            let init_script = format!(
                "window.__VANTA_INITIAL_UI_STATE__ = {ui_state_json};\
                 (function(){{\
                   try {{\
                     var t = window.__VANTA_INITIAL_UI_STATE__ && window.__VANTA_INITIAL_UI_STATE__.theme;\
                     var dark = t === 'dark' || (t !== 'light' && window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches);\
                     if (document.documentElement) document.documentElement.classList.toggle('dark', !!dark);\
                   }} catch (_) {{}}\
                 }})();"
            );

            if let Some(win_cfg) = app.config().app.windows.first().cloned() {
                let window = WebviewWindowBuilder::from_config(app.handle(), &win_cfg)?
                    .initialization_script(&init_script)
                    .on_navigation(is_allowed_app_url)
                    .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Deny)
                    .on_permission_request(|_, _| tauri::webview::PermissionResponse::Deny)
                    .visible(!silent_start)
                    .build()?;
                if silent_start {
                    let _ = window.hide();
                } else {
                    let _ = window.set_focus();
                }
            }

            // Sweep leftovers from earlier updates (interrupted core staging, Windows
            // installer temp dirs) off the main thread so they never delay first paint.
            let _ = tauri::async_runtime::spawn_blocking(move || {
                core::app_updater::cleanup_stale_update_artifacts(&cleanup_root);
            });

            // Auto-start the Mihomo core in the background. When the core isn't installed
            // yet, `start` downloads the matching release first (first-run bootstrap).
            let handle = app.handle().clone();
            let manager_for_start = core_manager.clone();
            tauri::async_runtime::spawn(async move {
                manager_for_start.apply_startup_safe_mode(cli_safe_mode).await;
                let status = manager_for_start.status().await;
                core::tray::sync_tray_menu(&handle, &status);
                if manager_for_start.is_safe_mode().await {
                    manager_for_start.publish_status(&handle).await;
                    return;
                }
                if let Err(err) = manager_for_start.start(&handle).await {
                    eprintln!("[vanta] auto-start core skipped: {err}");
                    manager_for_start.publish_status(&handle).await;
                }
            });

            // Background scheduler for periodic maintenance and profile refreshes
            core::scheduler::spawn_background_scheduler(app.handle().clone(), core_manager.clone());
            // Sole consumer of Mihomo's connection list: live UI snapshots + daily rollups
            core::traffic_stats::spawn_collector(app.handle().clone(), core_manager.clone());
            // Forward Mihomo's /traffic and /memory WebSockets to the webview over IPC events
            core::mihomo_stream::spawn_stream_forwarder(app.handle().clone(), core_manager.clone());

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
                let app_handle = window.app_handle();
                core::tray::enter_tray_background_mode(app_handle);
                core::window_state::set_main_window_active(false);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_meta,
            commands::get_runtime_status,
            commands::reconcile_runtime,
            commands::update_tray_summary,
            commands::get_geodata_status,
            commands::update_geodata,
            commands::import_local_geodata,
            commands::get_global_shortcut_status,
            commands::run_leak_check,
            commands::get_network_sensor,
            commands::apply_cli_proxy,
            commands::clear_cli_proxy,
            commands::clear_safe_mode,
            commands::report_frontend_error,
            commands::get_node_health_report,
            commands::get_node_health_samples,
            commands::open_leak_test_page,
            commands::get_leak_protection_status,
            commands::set_leak_protection,
            commands::set_leak_protection_strict,
            commands::get_core_update_status,
            commands::update_core,
            commands::get_app_update_status,
            commands::check_app_update,
            commands::install_app_update,
            commands::restart_app,
            commands::start_core,
            commands::stop_core,
            commands::restart_core,
            commands::get_settings,
            commands::get_protection_overview,
            commands::get_effective_config,
            commands::save_settings,
            commands::get_ui_state,
            commands::patch_ui_state,
            commands::set_proxy_mode,
            commands::set_system_proxy,
            commands::set_tun_enabled,
            commands::install_service,
            commands::uninstall_service,
            commands::list_profiles,
            commands::get_profile_edit_meta,
            commands::inspect_import_input,
            commands::inspect_import_file,
            commands::take_pending_deep_link,
            commands::import_profile_url,
            commands::import_profile_local,
            commands::import_nodes_as_profile,
            commands::refresh_profile,
            commands::rollback_profile_to_previous,
            commands::get_composition_diagnostics,
            commands::update_composition,
            commands::activate_profile,
            commands::get_profile_yaml,
            commands::save_profile_yaml,
            commands::delete_profile,
            commands::clone_profile_to_local,
            commands::update_profile_meta,
            commands::get_overrides,
            commands::get_policy_workspace,
            commands::dismiss_migration_report,
            commands::apply_overrides,
            commands::test_rule_match,
            commands::test_rule_match_preflight,
            commands::get_rule_workspace,
            commands::get_traffic_stats,
            commands::get_traffic_quarters,
            commands::clear_traffic_stats,
            commands::list_running_apps,
            commands::list_lan_addresses,
            commands::get_recent_logs,
            commands::export_logs,
            commands::clear_logs,
            commands::backup::get_backup_config,
            commands::backup::backup_gdrive_sign_in,
            commands::backup::save_backup_config,
            commands::backup::test_backup_connection,
            commands::backup::backup_now,
            commands::backup::backup_list_snapshots,
            commands::backup::backup_preview_restore,
            commands::backup::backup_restore,
            commands::mihomo::get_mihomo_proxies,
            commands::mihomo::get_mihomo_rules,
            commands::mihomo::get_mihomo_rule_providers,
            commands::mihomo::get_mihomo_proxy_providers,
            commands::mihomo::update_mihomo_proxy_provider,
            commands::mihomo::healthcheck_mihomo_proxy_provider,
            commands::mihomo::update_mihomo_rule_provider,
            commands::mihomo::unfix_mihomo_proxy_group,
            commands::mihomo::flush_mihomo_fakeip_cache,
            commands::mihomo::query_mihomo_dns,
            commands::mihomo::run_network_diagnostics,
            commands::mihomo::run_egress_diagnostics,
            commands::mihomo::select_mihomo_proxy,
            commands::mihomo::test_mihomo_node_delay,
            commands::mihomo::test_mihomo_group_delay,
            commands::mihomo::close_mihomo_connection,
            commands::mihomo::close_all_mihomo_connections,
            commands::mihomo::verify_rule_effect,
            commands::remote::list_remote_sources,
            commands::remote::preview_remote_pack,
            commands::remote::preview_remote_source_update,
            commands::remote::add_remote_source,
            commands::remote::update_remote_source,
            commands::remote::set_remote_source_bindings,
            commands::remote::set_remote_source_enabled,
            commands::remote::set_remote_set_enabled,
            commands::remote::set_remote_source_priority,
            commands::remote::remove_remote_source,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Vanta Tauri application");

    app.run(|app_handle, event| match event {
        // Graceful shutdown runs here, while the async runtime and Tauri event
        // loop are still alive. The exit is prevented once, cleanup runs, then the
        // exit is re-requested; `RunEvent::Exit` only keeps a sync safety net.
        RunEvent::ExitRequested { code, api, .. } => {
            let Some(core) = app_handle.try_state::<Arc<CoreManager>>() else {
                return;
            };
            match core.begin_shutdown() {
                ShutdownGate::Start => {
                    api.prevent_exit();
                    core::shortcuts::unregister_all(app_handle);
                    let handle = app_handle.clone();
                    let core = Arc::clone(core.inner());
                    tauri::async_runtime::spawn(async move {
                        core.shutdown_async().await;
                        core.finish_shutdown();
                        if code == Some(tauri::RESTART_EXIT_CODE) {
                            handle.restart();
                        } else {
                            handle.exit(code.unwrap_or(0));
                        }
                    });
                }
                // A second exit request arrived mid-cleanup: keep the process
                // alive until the graceful teardown finishes.
                ShutdownGate::Wait => api.prevent_exit(),
                ShutdownGate::Done => {}
            }
        }
        RunEvent::Exit => {
            core::shortcuts::unregister_all(app_handle);
            if let Some(core) = app_handle.try_state::<Arc<CoreManager>>() {
                core.shutdown_blocking();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            core::tray::show_main_window_from_reopen(app_handle);
        }
        _ => {}
    });
}

fn handle_deep_link_urls<'a>(app: &tauri::AppHandle, urls: impl IntoIterator<Item = &'a str>) {
    use tauri::Emitter;

    for raw in urls {
        if !raw.trim().to_ascii_lowercase().starts_with("clash://") {
            continue;
        }
        match core::import::build_pending_deep_link(raw) {
            Ok(pending) => {
                if let Some(slot) = app.try_state::<core::import::PendingDeepLinkSlot>() {
                    slot.set(pending);
                }
                core::tray::show_main_window(app);
                let _ = app.emit("deep-link-import", ());
                break;
            }
            Err(err) => {
                eprintln!("[vanta] ignored invalid deep link: {err}");
            }
        }
    }
}

/// Escape characters that could break out of (or terminate) the inline JS/JSON
/// assignment in the window initialization script.
fn escape_json_for_inline_script(json: &str) -> String {
    json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Only the bundled app origin (and the Vite dev server in debug builds) may be
/// loaded in the main webview. External URLs are opened via the OS browser instead.
fn is_allowed_app_url(url: &url::Url) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => {
            if url.host_str() == Some("tauri.localhost") {
                return true;
            }
            cfg!(debug_assertions)
                && matches!(url.host_str(), Some("localhost") | Some("127.0.0.1"))
                && url.port() == Some(1420)
        }
        "about" => url.as_str() == "about:blank",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_local_app_origins() {
        for allowed in [
            "tauri://localhost/",
            "http://tauri.localhost/",
            "https://tauri.localhost/index.html",
            "about:blank",
        ] {
            let url = url::Url::parse(allowed).unwrap();
            assert!(is_allowed_app_url(&url), "{allowed} should be allowed");
        }
        for denied in [
            "https://example.com/",
            "file:///etc/passwd",
            "http://tauri.localhost.evil.example/",
            "tauri://evil/",
            "javascript:alert(1)",
            "http://localhost:9999/",
        ] {
            let url = url::Url::parse(denied).unwrap();
            assert!(!is_allowed_app_url(&url), "{denied} should be denied");
        }
        let dev = url::Url::parse("http://localhost:1420/").unwrap();
        assert_eq!(is_allowed_app_url(&dev), cfg!(debug_assertions));
    }

    #[test]
    fn escapes_json_for_inline_script() {
        let original = "{\"theme\":\"</script>&<tag>\u{2028}\u{2029}\"}";
        let escaped = escape_json_for_inline_script(original);
        assert!(!escaped.contains('<'));
        assert!(!escaped.contains('>'));
        assert!(!escaped.contains('&'));
        assert!(!escaped.contains('\u{2028}'));
        assert!(!escaped.contains('\u{2029}'));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&escaped).unwrap(),
            serde_json::from_str::<serde_json::Value>(original).unwrap()
        );
    }
}
