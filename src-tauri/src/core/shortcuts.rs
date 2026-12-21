//! Rust-side global shortcut registration and status tracking.
//!
//! Uses `tauri-plugin-global-shortcut` strictly from Rust (no Webview capability).
//! Conflicts or OS errors are recorded in status without rolling back `AppSettings`.

use crate::core::manager::CoreManager;
use crate::core::models::{GlobalShortcutActionStatus, GlobalShortcutSettings};
use crate::core::tray;
use crate::core::window_state;
use crate::t;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Default)]
pub struct ShortcutStateStore(Mutex<Vec<GlobalShortcutActionStatus>>);

impl ShortcutStateStore {
    fn set(&self, statuses: Vec<GlobalShortcutActionStatus>) {
        let mut guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        *guard = statuses;
    }

    fn get(&self) -> Vec<GlobalShortcutActionStatus> {
        self.0.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }
}

#[derive(Clone, Copy)]
enum ShortcutAction {
    ToggleSystemProxy,
    ToggleTun,
    CycleMode,
    ToggleWindow,
}

impl ShortcutAction {
    fn key(self) -> &'static str {
        match self {
            Self::ToggleSystemProxy => "toggleSystemProxy",
            Self::ToggleTun => "toggleTun",
            Self::CycleMode => "cycleMode",
            Self::ToggleWindow => "toggleWindow",
        }
    }
}

fn dispatch_action(app: &AppHandle, action: ShortcutAction) {
    match action {
        ShortcutAction::ToggleWindow => {
            if let Some(window) = app.get_webview_window("main") {
                if window.is_visible().unwrap_or(false) {
                    let _ = window.hide();
                    tray::enter_tray_background_mode(app);
                    window_state::set_main_window_active(false);
                } else {
                    tray::show_main_window(app);
                }
            }
        }
        ShortcutAction::ToggleSystemProxy => {
            tray::spawn_toggle_system_proxy(app);
        }
        ShortcutAction::ToggleTun => {
            tray::spawn_toggle_tun(app);
        }
        ShortcutAction::CycleMode => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let Some(core) = handle
                    .try_state::<Arc<CoreManager>>()
                    .map(|state| Arc::clone(state.inner()))
                else {
                    return;
                };
                let current_mode = core.status().await.desired_mode;
                let next_mode = match current_mode.as_str() {
                    "rule" => "global",
                    "global" => "direct",
                    _ => "rule",
                };
                tray::spawn_mode_action(&handle, next_mode);
            });
        }
    }
}

struct ShortcutPlanEntry {
    action: ShortcutAction,
    shortcut: Option<String>,
    parsed: Option<Result<Shortcut, String>>,
}

fn plan_shortcuts(settings: &GlobalShortcutSettings) -> Vec<ShortcutPlanEntry> {
    [
        (
            ShortcutAction::ToggleSystemProxy,
            settings.toggle_system_proxy.as_deref(),
        ),
        (ShortcutAction::ToggleTun, settings.toggle_tun.as_deref()),
        (ShortcutAction::CycleMode, settings.cycle_mode.as_deref()),
        (
            ShortcutAction::ToggleWindow,
            settings.toggle_window.as_deref(),
        ),
    ]
    .into_iter()
    .map(|(action, raw)| {
        let shortcut = raw
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let parsed = shortcut.as_deref().map(|value| {
            Shortcut::from_str(value).map_err(|err| t!("core.shortcuts.invalidShortcut", e = err))
        });
        ShortcutPlanEntry {
            action,
            shortcut,
            parsed,
        }
    })
    .collect()
}

fn unregistered_status(
    action: ShortcutAction,
    shortcut: Option<String>,
    error: Option<String>,
) -> GlobalShortcutActionStatus {
    GlobalShortcutActionStatus {
        action: action.key().to_string(),
        shortcut,
        registered: false,
        error,
    }
}

pub fn sync_shortcuts(
    app: &AppHandle,
    settings: &GlobalShortcutSettings,
) -> Vec<GlobalShortcutActionStatus> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let plan = plan_shortcuts(settings);
    let mut statuses = Vec::with_capacity(plan.len());
    for entry in plan {
        let (Some(shortcut_str), Some(parsed)) = (entry.shortcut, entry.parsed) else {
            statuses.push(unregistered_status(entry.action, None, None));
            continue;
        };
        let parsed = match parsed {
            Ok(shortcut) => shortcut,
            Err(err) => {
                statuses.push(unregistered_status(
                    entry.action,
                    Some(shortcut_str),
                    Some(err),
                ));
                continue;
            }
        };
        let action = entry.action;
        match gs.on_shortcut(parsed, move |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                dispatch_action(app_handle, action);
            }
        }) {
            Ok(()) => {
                statuses.push(GlobalShortcutActionStatus {
                    action: entry.action.key().to_string(),
                    shortcut: Some(shortcut_str),
                    registered: true,
                    error: None,
                });
            }
            Err(err) => {
                statuses.push(unregistered_status(
                    entry.action,
                    Some(shortcut_str),
                    Some(t!("core.shortcuts.registerFailed", e = err)),
                ));
            }
        }
    }

    if let Some(store) = app.try_state::<ShortcutStateStore>() {
        store.set(statuses.clone());
    }
    statuses
}

pub fn current_status(app: &AppHandle) -> Vec<GlobalShortcutActionStatus> {
    app.try_state::<ShortcutStateStore>()
        .map(|store| store.get())
        .unwrap_or_default()
}

pub fn unregister_all(app: &AppHandle) {
    let _ = app.global_shortcut().unregister_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_plan_marks_empty_invalid_and_valid_entries() {
        let plan = plan_shortcuts(&GlobalShortcutSettings {
            toggle_system_proxy: Some("Command+Shift+K".into()),
            toggle_tun: Some("  ".into()),
            cycle_mode: Some("not-a-hotkey".into()),
            toggle_window: Some("F8".into()),
        });
        assert_eq!(plan.len(), 4);
        assert!(plan[0].parsed.as_ref().is_some_and(Result::is_ok));
        assert!(plan[1].shortcut.is_none());
        assert!(plan[1].parsed.is_none());
        assert!(plan[2].parsed.as_ref().is_some_and(Result::is_err));
        assert!(plan[2]
            .parsed
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_err()
            .contains("not-a-hotkey"));
        assert!(plan[3].parsed.as_ref().is_some_and(Result::is_ok));

        let keys: Vec<&str> = plan.iter().map(|entry| entry.action.key()).collect();
        assert_eq!(
            keys,
            vec![
                "toggleSystemProxy",
                "toggleTun",
                "cycleMode",
                "toggleWindow"
            ]
        );
    }
}
