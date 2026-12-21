//! Subscription usage (>=90%) and expiry (<=3 days) alert evaluation & dedup.
//!
//! State lives in `alert-state.json` (excluded from cloud backup snapshots).
//! Delivery uses `tauri-plugin-notification` best-effort from Rust plus an
//! in-app `"profile-alert"` fallback event so users still see warnings when
//! OS notification permission is denied.

use crate::core::models::ProfileMeta;
use crate::core::paths::AppPaths;
use crate::core::profile_store;
use crate::core::storage::{JsonFile, LoadOutcome};
use crate::t;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

const DAY_MS: i64 = 86_400_000;
const EXPIRY_SOON_WINDOW_MS: i64 = 3 * DAY_MS;
const EXPIRED_RECENT_WINDOW_MS: i64 = 7 * DAY_MS;
const MAX_ALERT_ENTRIES: usize = 200;

/// Serializes state load/evaluate/save across scheduler ticks and manual refreshes.
static ALERT_STATE_LOCK: Mutex<()> = Mutex::new(());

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

fn load_state(paths: &AppPaths) -> AlertStateFile {
    match JsonFile::standard(&paths.alert_state_file).load::<AlertStateFile>() {
        LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => value,
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => AlertStateFile::default(),
    }
}

fn save_state(paths: &AppPaths, state: &AlertStateFile) {
    let _ = JsonFile::standard(&paths.alert_state_file).save(state);
}

fn prune_state(state: &mut AlertStateFile, active_ids: &HashSet<&str>) {
    state.sent.retain(|key, _| {
        key.split_once(':')
            .is_some_and(|(profile_id, _)| active_ids.contains(profile_id))
    });
    if state.sent.len() > MAX_ALERT_ENTRIES {
        let mut entries: Vec<(String, i64)> = state.sent.drain().collect();
        entries.sort_by_key(|(_, ts)| std::cmp::Reverse(*ts));
        entries.truncate(MAX_ALERT_ENTRIES);
        state.sent = entries.into_iter().collect();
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

        // Usage >= 90%
        if profile.total_bytes > 0 {
            let used = u128::from(profile.used_bytes);
            let total = u128::from(profile.total_bytes);
            let at_threshold = used.saturating_mul(100) >= total.saturating_mul(90);
            let usage_prefix = format!("{}:usage:", profile.id);
            if at_threshold {
                let cycle_key =
                    format!("{}:{}", profile.total_bytes, profile.expire_at.unwrap_or(0));
                let dedup_key = format!("{}:{cycle_key}", usage_prefix);
                if !state.sent.contains_key(&dedup_key) {
                    let pct = ((used.saturating_mul(100)) / total).min(999);
                    state.sent.insert(dedup_key, now_ms);
                    alerts.push(ProfileAlertEvent {
                        profile_id: profile.id.clone(),
                        profile_name: profile.name.clone(),
                        kind: "usage".to_string(),
                        title: t!("core.alerts.usageTitle", name = profile.name),
                        body: t!("core.alerts.usageBody", percent = pct),
                    });
                }
            } else {
                // Quota dropped below 90% (new billing cycle/reset): allow the next
                // crossing to alert even if total_bytes/expire_at are unchanged.
                state.sent.retain(|key, _| !key.starts_with(&usage_prefix));
            }
        }

        // Expiry within 3 days (or expired within the past 7 days)
        if let Some(expire_ms) = profile.expire_at.filter(|ms| *ms > 0) {
            let remaining = expire_ms.saturating_sub(now_ms);
            let is_soon = remaining > 0 && remaining <= EXPIRY_SOON_WINDOW_MS;
            let is_recent_expired =
                expire_ms <= now_ms && now_ms.saturating_sub(expire_ms) <= EXPIRED_RECENT_WINDOW_MS;
            if is_soon || is_recent_expired {
                let dedup_key = format!("{}:expiry:{expire_ms}", profile.id);
                if !state.sent.contains_key(&dedup_key) {
                    state.sent.insert(dedup_key, now_ms);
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
        }
    }
    alerts
}

pub fn check_and_notify_profile_alerts(app: &AppHandle, paths: &AppPaths) {
    use tauri_plugin_notification::NotificationExt;

    let profiles = profile_store::load_profiles(paths);
    let alerts = {
        let _guard = ALERT_STATE_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let mut state = load_state(paths);
        let before = state.sent.clone();
        let alerts = evaluate_profile_alerts(&profiles, &mut state, Utc::now().timestamp_millis());
        if state.sent != before {
            save_state(paths, &state);
        }
        alerts
    };
    for alert in alerts {
        let delivered = app
            .notification()
            .builder()
            .title(&alert.title)
            .body(&alert.body)
            .show()
            .is_ok();
        // In-app toast is the fallback when the OS denied/failed the notification,
        // not a duplicate of every successful system notification.
        if !delivered {
            let _ = app.emit("profile-alert", &alert);
        }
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
            // Just under 90%: no alert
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

        // Second check in same cycle is deduplicated
        let second = evaluate_profile_alerts(&profiles, &mut state, now + 60_000);
        assert!(second.is_empty());

        // Renewed expiry cycle re-triggers alerts
        let renewed = vec![remote_profile(
            "p2",
            u64::MAX / 10 * 9 + 5,
            u64::MAX,
            Some(now + 3 * DAY_MS),
        )];
        let third = evaluate_profile_alerts(&renewed, &mut state, now + 120_000);
        assert_eq!(third.len(), 2);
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
}
