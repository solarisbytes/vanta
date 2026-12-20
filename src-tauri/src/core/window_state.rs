//! Best-effort visibility check for the main webview window.
//!
//! Background telemetry loops use this to shed work while the app lives in the
//! tray or is minimized. Mihomo keeps running and the tray keeps its own live
//! traffic counters; only the 1 Hz webview IPC/state updates are throttled.

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager};

/// Last observed visibility of the main window. Starts optimistic so startup
/// telemetry is never suppressed before the first probe.
static MAIN_WINDOW_ACTIVE: AtomicBool = AtomicBool::new(true);

/// Cached visibility snapshot; lock-free and safe to read from any task without
/// blocking on the event loop.
pub fn main_window_active() -> bool {
    MAIN_WINDOW_ACTIVE.load(Ordering::Relaxed)
}

/// Record the main window visibility known by an explicit show/hide path.
pub fn set_main_window_active(active: bool) {
    MAIN_WINDOW_ACTIVE.store(active, Ordering::Relaxed);
}

/// Whether the main window is currently shown (`None` when the window is
/// missing). Unlike `query_main_window_active`, a minimized window still counts
/// as visible here so clicking the tray can restore it.
#[cfg(target_os = "macos")]
pub fn query_main_window_visible(app: &AppHandle) -> Option<bool> {
    let window = app.get_webview_window("main")?;
    Some(window.is_visible().unwrap_or(true))
}

/// Query the main window visibility right now (`None` when the window is
/// missing). Tauri executes window getters inline when already on the main
/// thread, so tray click handlers (main thread) may call this without risking
/// an event-loop round trip.
pub fn query_main_window_active(app: &AppHandle) -> Option<bool> {
    let window = app.get_webview_window("main")?;
    let visible = window.is_visible().unwrap_or(true);
    Some(visible && !window.is_minimized().unwrap_or(false))
}

/// Query the main window's native state off the async worker threads and cache
/// it. Falls back to `true` when the window or its state is unavailable so
/// telemetry never stalls permanently.
pub async fn refresh_main_window_activity(app: &AppHandle) -> bool {
    let app_handle = app.clone();
    let active = tauri::async_runtime::spawn_blocking(move || {
        query_main_window_active(&app_handle).unwrap_or(true)
    })
    .await
    .unwrap_or(true);
    MAIN_WINDOW_ACTIVE.store(active, Ordering::Relaxed);
    active
}
