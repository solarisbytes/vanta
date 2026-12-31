//! Subscription usage (>=90%) and expiry (<=3 days) alert evaluation & dedup.
//!
//! State lives in `alert-state.json` (excluded from cloud backup snapshots).
//! The in-app `"profile-alert"` event is the guaranteed delivery channel. OS
//! notifications are best-effort supplementary delivery when no Vanta window
//! is focused: on desktop `tauri-plugin-notification` reports permission as
//! granted unconditionally and `show()` returns before the async OS call, so
//! it cannot acknowledge actual delivery. The in-app event is therefore always
//! emitted, otherwise alerts are silently missed when the OS suppresses them.

use crate::core::models::ProfileMeta;
use crate::core::paths::AppPaths;
use crate::core::profile_store;
use crate::core::sources::{store::load_sources_raw, SourceStatus, SourcesFile};
use crate::core::storage::{JsonFile, LoadOutcome};
use crate::t;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::PermissionState;

const DAY_MS: i64 = 86_400_000;
const EXPIRY_SOON_WINDOW_MS: i64 = 3 * DAY_MS;
const EXPIRED_RECENT_WINDOW_MS: i64 = 7 * DAY_MS;
const MAX_ALERT_ENTRIES: usize = 200;

/// Serializes state load/evaluate/save across scheduler ticks and manual refreshes.
static ALERT_STATE_LOCK: Mutex<()> = Mutex::new(());
/// Deduplicates user-visible errors when the alert state cannot be saved.
static ALERT_SAVE_ERROR_GATE: Mutex<AlertSaveErrorGate> =
    Mutex::new(AlertSaveErrorGate { last: None });

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertStateFile {
    #[serde(default)]
    pub sent: HashMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileAlertEvent {
    pub profile_id: String,
    pub profile_name: String,
    /// `"usage"` | `"expiry"`
    pub kind: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSourceAlertEvent {
    pub source_id: String,
    pub source_name: String,
    pub category: String,
    pub title: String,
    pub body: String,
}

fn load_state(paths: &AppPaths) -> AlertStateFile {
    match JsonFile::standard(&paths.alert_state_file).load::<AlertStateFile>() {
        LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => value,
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => AlertStateFile::default(),
    }
}

fn save_state(paths: &AppPaths, state: &AlertStateFile) -> Result<(), String> {
    JsonFile::standard(&paths.alert_state_file).save(state)
}

fn prune_state(state: &mut AlertStateFile, active_ids: &HashSet<&str>) {
    state.sent.retain(|key, _| {
        if key.starts_with("remote:") {
            return true;
        }
        key.split_once(':')
            .is_some_and(|(profile_id, _)| active_ids.contains(profile_id))
    });
    // Each active profile can legitimately hold a usage key plus an expiry
    // key (and, briefly, legacy/extended cycle keys). Never cap below the
    // number of keys the active profiles need, otherwise pruning would drop a
    // live dedup entry and re-fire the same alert on the next tick.
    let cap = MAX_ALERT_ENTRIES.max(active_ids.len().saturating_mul(2));
    if state.sent.len() > cap {
        let mut entries: Vec<(String, i64)> = state.sent.drain().collect();
        entries.sort_by_key(|(_, ts)| std::cmp::Reverse(*ts));
        entries.truncate(cap);
        state.sent = entries.into_iter().collect();
    }
}

#[derive(Default)]
struct AlertSaveErrorGate {
    last: Option<String>,
}

impl AlertSaveErrorGate {
    /// Returns true only when a new/changed error should be surfaced.
    fn observe(&mut self, error: Option<&str>) -> bool {
        match error {
            Some(error) if self.last.as_deref() != Some(error) => {
                self.last = Some(error.to_string());
                true
            }
            Some(_) => false,
            None => {
                self.last = None;
                false
            }
        }
    }
}

/// Persist changed alert state before any alert is delivered. If saving
/// fails, restore the previous dedup state and suppress this tick's alerts;
/// otherwise every scheduler tick would re-deliver the same notification
/// while the file is unwritable. The caller surfaces one deduplicated error.
#[cfg(test)]
fn commit_alert_state(
    paths: &AppPaths,
    before: &AlertStateFile,
    state: AlertStateFile,
    mut alerts: Vec<ProfileAlertEvent>,
) -> (AlertStateFile, Vec<ProfileAlertEvent>, Option<String>) {
    if state.sent == before.sent {
        return (state, alerts, None);
    }
    match save_state(paths, &state) {
        Ok(()) => (state, alerts, None),
        Err(error) => {
            alerts.clear();
            (before.clone(), alerts, Some(error))
        }
    }
}

pub fn evaluate_profile_alerts(
    profiles: &[ProfileMeta],
    state: &mut AlertStateFile,
    now_ms: i64,
) -> Vec<ProfileAlertEvent> {
    let active_ids: HashSet<&str> = profiles.iter().map(|p| p.id.as_str()).collect();
    prune_state(state, &active_ids);

    let mut alerts = Vec::new();
    for profile in profiles {
        if profile.profile_type != "remote" {
            continue;
        }

        if profile.total_bytes > 0 {
            let used = u128::from(profile.used_bytes);
            let total = u128::from(profile.total_bytes);
            let at_threshold = used.saturating_mul(100) >= total.saturating_mul(90);
            let usage_key = format!("{}:usage", profile.id);
            let legacy_usage_prefix = format!("{usage_key}:");
            if at_threshold {
                // Key only on profile + alert kind. total_bytes/expire_at are
                // mutable subscription metadata and must not re-alert while the
                // quota remains above the threshold.
                let legacy_seen = state
                    .sent
                    .keys()
                    .any(|key| key.starts_with(&legacy_usage_prefix));
                if !state.sent.contains_key(&usage_key) {
                    if legacy_seen {
                        state.sent.insert(usage_key.clone(), now_ms);
                    } else {
                        state.sent.insert(usage_key.clone(), now_ms);
                        let pct = ((used.saturating_mul(100)) / total).min(999);
                        alerts.push(ProfileAlertEvent {
                            profile_id: profile.id.clone(),
                            profile_name: profile.name.clone(),
                            kind: "usage".to_string(),
                            title: t!("core.alerts.usageTitle", name = profile.name),
                            body: t!("core.alerts.usageBody", percent = pct),
                        });
                    }
                }
                // Drop superseded per-cycle legacy keys once the stable key exists.
                state
                    .sent
                    .retain(|key, _| key == &usage_key || !key.starts_with(&legacy_usage_prefix));
            } else {
                // Quota dropped below 90% (new billing cycle/reset): allow the next
                // crossing to alert even if total_bytes/expire_at are unchanged.
                state
                    .sent
                    .retain(|key, _| key != &usage_key && !key.starts_with(&legacy_usage_prefix));
            }
        } else {
            let usage_key = format!("{}:usage", profile.id);
            let legacy_usage_prefix = format!("{usage_key}:");
            state
                .sent
                .retain(|key, _| key != &usage_key && !key.starts_with(&legacy_usage_prefix));
        }

        // Expiry within 3 days (or expired within the past 7 days)
        if let Some(expire_ms) = profile.expire_at.filter(|ms| *ms > 0) {
            let expiry_prefix = format!("{}:expiry:", profile.id);
            let soon_key = format!("{}:expiry:soon:{}", profile.id, expire_ms);
            let expired_key = format!("{}:expiry:expired:{}", profile.id, expire_ms);
            // Remove dedup keys for previous expiry cycles of this profile.
            state.sent.retain(|key, _| {
                !key.starts_with(&expiry_prefix) || key == &soon_key || key == &expired_key
            });
            let remaining = expire_ms.saturating_sub(now_ms);
            let is_soon = remaining > 0 && remaining <= EXPIRY_SOON_WINDOW_MS;
            let is_recent_expired =
                expire_ms <= now_ms && now_ms.saturating_sub(expire_ms) <= EXPIRED_RECENT_WINDOW_MS;
            if is_soon || is_recent_expired {
                let dedup_key = if is_recent_expired {
                    expired_key.clone()
                } else {
                    soon_key.clone()
                };
                if let std::collections::hash_map::Entry::Vacant(e) = state.sent.entry(dedup_key) {
                    e.insert(now_ms);
                    if is_recent_expired {
                        // The "soon" stage is superseded by "expired".
                        state.sent.remove(&soon_key);
                    }
                    let body = if is_recent_expired {
                        t!("core.alerts.expiredBody")
                    } else {
                        let days = ((remaining + DAY_MS - 1) / DAY_MS).max(1);
                        t!("core.alerts.expirySoonBody", days = days)
                    };
                    alerts.push(ProfileAlertEvent {
                        profile_id: profile.id.clone(),
                        profile_name: profile.name.clone(),
                        kind: "expiry".to_string(),
                        title: t!("core.alerts.expiryTitle", name = profile.name),
                        body,
                    });
                }
            }
        } else {
            let expiry_prefix = format!("{}:expiry:", profile.id);
            state.sent.retain(|key, _| !key.starts_with(&expiry_prefix));
        }
    }
    prune_state(state, &active_ids);
    alerts
}

pub fn evaluate_remote_source_alerts(
    sources: &SourcesFile,
    state: &mut AlertStateFile,
    now_ms: i64,
) -> Vec<RemoteSourceAlertEvent> {
    let active_ids: HashSet<&str> = sources.sources.iter().map(|s| s.id.as_str()).collect();
    state.sent.retain(|key, _| {
        let Some(rest) = key.strip_prefix("remote:") else {
            return true;
        };
        rest.split_once(':')
            .is_some_and(|(source_id, _)| active_ids.contains(source_id))
    });
    let mut alerts = Vec::new();
    for source in &sources.sources {
        let prefix = format!("remote:{}:", source.id);
        if !source.enabled {
            state
                .sent
                .retain(|existing, _| !existing.starts_with(&prefix));
            continue;
        }
        let category = match source.status {
            SourceStatus::Error => source
                .last_error
                .as_ref()
                .map(|err| err.code.clone())
                .unwrap_or_else(|| "error".to_string()),
            SourceStatus::Stale => "stale".to_string(),
            _ => {
                state
                    .sent
                    .retain(|existing, _| !existing.starts_with(&prefix));
                continue;
            }
        };
        let key = format!("{prefix}{category}");
        state
            .sent
            .retain(|existing, _| !existing.starts_with(&prefix) || existing == &key);
        if let std::collections::hash_map::Entry::Vacant(e) = state.sent.entry(key) {
            e.insert(now_ms);
            let message = source
                .last_error
                .as_ref()
                .map(|err| err.message.clone())
                .unwrap_or_default();
            let title = if category == "stale" {
                t!("core.alerts.remoteStaleTitle", name = source.name)
            } else {
                t!("core.alerts.remoteErrorTitle", name = source.name)
            };
            let body = if message.is_empty() {
                t!("core.alerts.remoteErrorBody")
            } else {
                message
            };
            alerts.push(RemoteSourceAlertEvent {
                source_id: source.id.clone(),
                source_name: source.name.clone(),
                category,
                title,
                body,
            });
        }
    }
    let cap = MAX_ALERT_ENTRIES.max(active_ids.len().saturating_mul(2));
    if state.sent.len() > cap {
        let mut entries: Vec<(String, i64)> = state.sent.drain().collect();
        entries.sort_by_key(|(_, ts)| std::cmp::Reverse(*ts));
        entries.truncate(cap);
        state.sent = entries.into_iter().collect();
    }
    alerts
}

fn should_attempt_os_notification(any_window_focused: bool) -> bool {
    !any_window_focused
}

fn deliver_remote_alert(app: &AppHandle, alert: &RemoteSourceAlertEvent) {
    use tauri_plugin_notification::NotificationExt;
    let _ = app.emit("remote-source-alert", alert);
    let any_window_focused = app
        .webview_windows()
        .values()
        .any(|window| window.is_focused().unwrap_or(false));
    if !should_attempt_os_notification(any_window_focused) {
        return;
    }
    let notification = app.notification();
    let permission = match notification.permission_state() {
        Ok(permission) => permission,
        Err(_) => return,
    };
    let granted = match permission {
        PermissionState::Granted => true,
        PermissionState::Prompt | PermissionState::PromptWithRationale => matches!(
            notification.request_permission(),
            Ok(PermissionState::Granted)
        ),
        PermissionState::Denied => false,
    };
    if granted {
        let _ = notification
            .builder()
            .title(&alert.title)
            .body(&alert.body)
            .show();
    }
}

fn deliver_profile_alert(app: &AppHandle, alert: &ProfileAlertEvent) {
    use tauri_plugin_notification::NotificationExt;

    // Guaranteed channel: always visible in the app (even when the OS refuses
    // or suppresses notifications). This event is intentionally not gated on
    // the unacknowledgeable plugin `show()` result.
    let _ = app.emit("profile-alert", alert);

    let any_window_focused = app
        .webview_windows()
        .values()
        .any(|window| window.is_focused().unwrap_or(false));
    if !should_attempt_os_notification(any_window_focused) {
        return;
    }
    let notification = app.notification();
    let permission = match notification.permission_state() {
        Ok(permission) => permission,
        Err(_) => return,
    };
    let granted = match permission {
        PermissionState::Granted => true,
        PermissionState::Prompt | PermissionState::PromptWithRationale => matches!(
            notification.request_permission(),
            Ok(PermissionState::Granted)
        ),
        PermissionState::Denied => false,
    };
    if granted {
        let _ = notification
            .builder()
            .title(&alert.title)
            .body(&alert.body)
            .show();
    }
}

pub fn check_and_notify_profile_alerts(app: &AppHandle, paths: &AppPaths) {
    let profiles = profile_store::load_profiles(paths);
    let sources = load_sources_raw(paths).unwrap_or_default();
    let (alerts, remote_alerts, save_error) = {
        let _guard = ALERT_STATE_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let state = load_state(paths);
        let before = state.clone();
        let mut evaluated = state;
        let now = Utc::now().timestamp_millis();
        let mut alerts = evaluate_profile_alerts(&profiles, &mut evaluated, now);
        let remote_alerts = evaluate_remote_source_alerts(&sources, &mut evaluated, now);
        if evaluated.sent == before.sent {
            (alerts, remote_alerts, None)
        } else if let Err(error) = save_state(paths, &evaluated) {
            alerts.clear();
            (alerts, Vec::new(), Some(error))
        } else {
            (alerts, remote_alerts, None)
        }
    };

    let should_surface = {
        let mut gate = ALERT_SAVE_ERROR_GATE
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        gate.observe(save_error.as_deref())
    };
    if should_surface {
        if let Some(error) = save_error.as_deref() {
            eprintln!("[vanta] 保存订阅提醒状态失败: {error}");
            let _ = app.emit(
                "background-error",
                serde_json::json!({"source": "alerts", "message": error}),
            );
        }
    }
    for alert in &alerts {
        deliver_profile_alert(app, alert);
    }
    for alert in &remote_alerts {
        deliver_remote_alert(app, alert);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::ProfileFetchMode;
    use std::collections::BTreeMap;

    fn remote_profile(id: &str, used: u64, total: u64, expire_at: Option<i64>) -> ProfileMeta {
        ProfileMeta {
            id: id.to_string(),
            name: format!("Sub {id}"),
            url: Some("https://example.com/sub".to_string()),
            headers: BTreeMap::new(),
            fetch_mode: ProfileFetchMode::Auto,
            profile_type: "remote".to_string(),
            updated_at: 0,
            used_bytes: used,
            total_bytes: total,
            expire_at,
            node_count: 1,
            rule_count: 1,
            has_previous_version: false,
        }
    }

    #[test]
    fn triggers_usage_and_expiry_alerts_with_overflow_safety_and_dedup() {
        let now = 1_700_000_000_000_i64;
        let profiles = vec![
            remote_profile("p1", 89, 100, Some(now + 10 * DAY_MS)),
            // Exactly 90% with large u64 values (tests u128 arithmetic)
            remote_profile(
                "p2",
                u64::MAX / 10 * 9 + 5,
                u64::MAX,
                Some(now + 2 * DAY_MS),
            ),
        ];
        let mut state = AlertStateFile::default();
        let first = evaluate_profile_alerts(&profiles, &mut state, now);
        assert_eq!(first.len(), 2);
        assert!(first
            .iter()
            .any(|a| a.profile_id == "p2" && a.kind == "usage"));
        assert!(first
            .iter()
            .any(|a| a.profile_id == "p2" && a.kind == "expiry"));

        let second = evaluate_profile_alerts(&profiles, &mut state, now + 60_000);
        assert!(second.is_empty());

        // Renewed expiry cycle re-triggers the expiry alert; the usage alert
        // stays deduplicated because its stable key depends only on profile id.
        let renewed = vec![remote_profile(
            "p2",
            u64::MAX / 10 * 9 + 5,
            u64::MAX,
            Some(now + 3 * DAY_MS),
        )];
        let third = evaluate_profile_alerts(&renewed, &mut state, now + 120_000);
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].kind, "expiry");
    }

    #[test]
    fn usage_alert_retriggers_after_quota_reset() {
        let now = 1_700_000_000_000_i64;
        let mut state = AlertStateFile::default();
        let high = vec![remote_profile("p1", 95, 100, Some(now + 10 * DAY_MS))];
        assert_eq!(evaluate_profile_alerts(&high, &mut state, now).len(), 1);
        assert!(evaluate_profile_alerts(&high, &mut state, now + 60_000).is_empty());

        // Quota reset below threshold clears the dedup key for the next cycle.
        let reset = vec![remote_profile("p1", 10, 100, Some(now + 10 * DAY_MS))];
        assert!(evaluate_profile_alerts(&reset, &mut state, now + 120_000).is_empty());
        let high_again = vec![remote_profile("p1", 91, 100, Some(now + 10 * DAY_MS))];
        assert_eq!(
            evaluate_profile_alerts(&high_again, &mut state, now + 180_000).len(),
            1
        );
    }

    #[test]
    fn prunes_deleted_profiles_from_alert_state() {
        let now = 1_700_000_000_000_i64;
        let mut state = AlertStateFile::default();
        state.sent.insert("deleted:usage:100:0".to_string(), now);
        let active = vec![remote_profile("alive", 10, 100, None)];
        let _ = evaluate_profile_alerts(&active, &mut state, now);
        assert!(!state.sent.contains_key("deleted:usage:100:0"));
    }

    #[test]
    fn usage_dedup_is_stable_when_quota_metadata_changes() {
        let now = 1_700_000_000_000_i64;
        let mut state = AlertStateFile::default();
        let high = vec![remote_profile("p1", 95, 100, Some(now + 10 * DAY_MS))];
        let first = evaluate_profile_alerts(&high, &mut state, now);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].kind, "usage");
        assert!(state.sent.contains_key("p1:usage"));

        // total_bytes and expire_at changed while usage stayed >=90%: this is
        // the same alert condition and must not fire again.
        let updated = vec![remote_profile("p1", 191, 200, Some(now + 20 * DAY_MS))];
        let second = evaluate_profile_alerts(&updated, &mut state, now + 60_000);
        assert!(second.is_empty(), "unexpected duplicate alerts: {second:?}");
        assert!(state.sent.contains_key("p1:usage"));
    }

    #[test]
    fn expiry_soon_then_expired_are_separate_stages() {
        let now = 1_700_000_000_000_i64;
        let mut state = AlertStateFile::default();
        let expire = now + 2 * DAY_MS;
        let soon = vec![remote_profile("p1", 0, 0, Some(expire))];
        let first = evaluate_profile_alerts(&soon, &mut state, now);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].kind, "expiry");
        assert!(state.sent.contains_key(&format!("p1:expiry:soon:{expire}")));
        assert!(evaluate_profile_alerts(&soon, &mut state, now + 60_000).is_empty());

        let expired = vec![remote_profile("p1", 0, 0, Some(expire))];
        let after = evaluate_profile_alerts(&expired, &mut state, expire + 1_000);
        assert_eq!(
            after.len(),
            1,
            "expired stage must not be blocked by soon stage"
        );
        assert_eq!(after[0].kind, "expiry");
        assert!(state
            .sent
            .contains_key(&format!("p1:expiry:expired:{expire}")));
        assert!(
            evaluate_profile_alerts(&expired, &mut state, expire + 2_000).is_empty(),
            "expired stage itself is deduplicated"
        );
    }

    #[test]
    fn alert_state_cap_grows_for_many_active_profiles_to_avoid_re_alerting() {
        let now = 1_700_000_000_000_i64;
        let profiles: Vec<ProfileMeta> = (0..120)
            .map(|index| remote_profile(&format!("p{index}"), 95, 100, Some(now + 2 * DAY_MS)))
            .collect();
        let mut state = AlertStateFile::default();
        let first = evaluate_profile_alerts(&profiles, &mut state, now);
        assert_eq!(first.len(), 240);
        assert_eq!(state.sent.len(), 240);
        let second = evaluate_profile_alerts(&profiles, &mut state, now + 60_000);
        assert!(
            second.is_empty(),
            "cap pruning must not drop live keys of active profiles"
        );
        assert_eq!(state.sent.len(), 240);
    }

    #[test]
    fn failed_state_save_rolls_back_dedup_and_suppresses_alerts() {
        let now = 1_700_000_000_000_i64;
        let root = std::env::temp_dir().join(format!(
            "vanta-alerts-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut paths = AppPaths::resolve(root.join("data")).unwrap();
        // Parent path is a regular file, so create_dir_all / the atomic save
        // must fail.
        let blocked = root.join("blocked");
        std::fs::write(&blocked, "not a directory").unwrap();
        paths.alert_state_file = blocked.join("alert-state.json");

        let profiles = vec![remote_profile("p1", 95, 100, None)];
        let before = AlertStateFile::default();
        let mut evaluated = before.clone();
        let alerts = evaluate_profile_alerts(&profiles, &mut evaluated, now);
        assert_eq!(alerts.len(), 1);
        assert!(evaluated.sent.contains_key("p1:usage"));

        let (rolled_back, delivered, error) =
            commit_alert_state(&paths, &before, evaluated, alerts);
        assert!(error.is_some(), "save failure must be surfaced");
        assert!(
            delivered.is_empty(),
            "alerts must not fire if state cannot persist"
        );
        assert!(rolled_back.sent.is_empty(), "dedup state must roll back");

        // Next tick evaluates the same alert again rather than treating it as sent.
        let mut retry = rolled_back;
        let again = evaluate_profile_alerts(&profiles, &mut retry, now + 1_000);
        assert_eq!(again.len(), 1);
        assert!(save_state(&paths, &retry).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn save_error_gate_surfaces_once_per_changed_error_and_resets() {
        let mut gate = AlertSaveErrorGate::default();
        assert!(gate.observe(Some("disk full")));
        assert!(!gate.observe(Some("disk full")));
        assert!(gate.observe(Some("permission denied")));
        assert!(!gate.observe(None));
        assert!(gate.observe(Some("disk full")));
    }

    #[test]
    fn os_notification_is_only_a_supplement_when_no_window_is_focused() {
        assert!(should_attempt_os_notification(false));
        assert!(!should_attempt_os_notification(true));
    }
}
