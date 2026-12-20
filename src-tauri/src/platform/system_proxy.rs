use crate::t;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysproxy::Sysproxy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedSystemProxy {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}

impl ObservedSystemProxy {
    pub fn matches_vanta(&self, expected_port: u16) -> bool {
        self.enabled && is_vanta_endpoint(&self.host, self.port, expected_port)
    }
}

fn is_vanta_endpoint(host: &str, port: u16, expected_port: u16) -> bool {
    port == expected_port && (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"))
}

/// Persisted ownership record inside the app data dir. Kept next to settings so
/// a crash or an exit path that cannot take the manager lock can still restore.
pub const OWNER_FILE_NAME: &str = "system-proxy-owner.json";

pub fn owner_state_path(root: &Path) -> PathBuf {
    root.join(OWNER_FILE_NAME)
}

fn disabled_proxy() -> Sysproxy {
    Sysproxy {
        enable: false,
        host: String::new(),
        port: 0,
        bypass: String::new(),
    }
}

/// Complete OS proxy state captured before Vanta takes ownership. Restoring the
/// snapshot returns the user to the proxy they had before Vanta was enabled.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ProxySnapshot {
    enable: bool,
    host: String,
    port: u16,
    bypass: String,
}

impl ProxySnapshot {
    fn from_proxy(proxy: &Sysproxy) -> Self {
        Self {
            enable: proxy.enable,
            host: proxy.host.clone(),
            port: proxy.port,
            bypass: proxy.bypass.clone(),
        }
    }

    fn to_proxy(&self) -> Sysproxy {
        Sysproxy {
            enable: self.enable,
            host: self.host.clone(),
            port: self.port,
            bypass: self.bypass.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnershipRecord {
    baseline: Option<ProxySnapshot>,
    applied_host: String,
    applied_port: u16,
}

/// Owns only the OS proxy changes made by Vanta.
///
/// Before the first enable, the previous OS proxy is snapshotted. Releasing
/// control restores that snapshot (usually "off") only when the current OS
/// proxy still points to the endpoint Vanta installed. Changes made meanwhile
/// by the user, another VPN client or macOS itself are never overwritten.
/// Ownership survives crashes so the next launch can reconcile it.
#[derive(Debug, Default)]
pub struct SystemProxyManager {
    state_path: Option<PathBuf>,
    enabled_by_app: bool,
    baseline: Option<ProxySnapshot>,
    applied_host: String,
    applied_port: u16,
    cached_observed: Option<(Instant, bool)>,
}

impl SystemProxyManager {
    pub fn new(state_path: PathBuf) -> Self {
        let mut manager = Self {
            state_path: Some(state_path),
            ..Self::default()
        };
        if let Some(path) = &manager.state_path {
            match fs::read_to_string(path)
                .ok()
                .and_then(|raw| serde_json::from_str::<OwnershipRecord>(&raw).ok())
            {
                Some(record) if record.applied_port > 0 => {
                    manager.enabled_by_app = true;
                    manager.baseline = record.baseline;
                    manager.applied_host = record.applied_host;
                    manager.applied_port = record.applied_port;
                }
                None if path.exists() => {
                    // A corrupt ownership file cannot tell us what to restore.
                    let _ = fs::remove_file(path);
                }
                _ => {}
            }
        }
        manager
    }

    fn persist_ownership(&self) {
        let Some(path) = &self.state_path else {
            return;
        };
        if !self.enabled_by_app {
            let _ = fs::remove_file(path);
            return;
        }
        let record = OwnershipRecord {
            baseline: self.baseline.clone(),
            applied_host: self.applied_host.clone(),
            applied_port: self.applied_port,
        };
        let Ok(serialized) = serde_json::to_string_pretty(&record) else {
            return;
        };
        let temp_path = path.with_extension("json.tmp");
        if fs::write(&temp_path, serialized).is_err() {
            return;
        }
        set_private_permissions(&temp_path);
        if fs::rename(&temp_path, path).is_err() {
            let _ = fs::remove_file(&temp_path);
        }
    }

    fn clear_ownership(&mut self) {
        self.enabled_by_app = false;
        self.baseline = None;
        self.applied_host.clear();
        self.applied_port = 0;
        if let Some(path) = &self.state_path {
            let _ = fs::remove_file(path);
        }
    }

    pub fn apply(&mut self, enable: bool, port: u16, bypass_list: &str) -> Result<(), String> {
        if !enable {
            if self.enabled_by_app {
                return self.restore_owned();
            }
            // Ownership can be lost (e.g. corrupt/deleted state file) while the OS
            // proxy still points at Vanta's endpoint. Disable that stale self-owned
            // endpoint, but never touch a proxy that points somewhere else.
            let points_to_vanta = Sysproxy::get_system_proxy().ok().is_some_and(|current| {
                current.enable && is_vanta_endpoint(&current.host, current.port, port)
            });
            if points_to_vanta {
                disabled_proxy()
                    .set_system_proxy()
                    .map_err(|e| t!("platform.system_proxy.setSystemProxyFailed", e = e))?;
                self.cached_observed = Some((Instant::now(), false));
            }
            return Ok(());
        }

        if !self.enabled_by_app {
            // Ignore a leftover endpoint that already points to this Vanta
            // listener (for example after a crash that lost the ownership state file):
            // treating it as the baseline would restore Vanta on exit.
            self.baseline = Sysproxy::get_system_proxy()
                .ok()
                .map(|current| ProxySnapshot::from_proxy(&current))
                .filter(|current| {
                    !(current.enable && is_vanta_endpoint(&current.host, current.port, port))
                });
        }

        let proxy = Sysproxy {
            enable: true,
            host: "127.0.0.1".to_string(),
            port,
            bypass: bypass_list.to_string(),
        };
        proxy
            .set_system_proxy()
            .map_err(|e| t!("platform.system_proxy.setSystemProxyFailed", e = e))?;

        self.enabled_by_app = true;
        self.applied_host = "127.0.0.1".to_string();
        self.applied_port = port;
        self.cached_observed = Some((Instant::now(), true));
        self.persist_ownership();
        Ok(())
    }

    /// Hand ownership back without changing a proxy that someone else changed
    /// since Vanta enabled it.
    fn restore_owned(&mut self) -> Result<(), String> {
        if !self.enabled_by_app {
            return Ok(());
        }
        let current = Sysproxy::get_system_proxy()
            .map_err(|e| t!("platform.system_proxy.readCurrentSystemProxyFailed", e = e))?;
        let still_ours = current.enable
            && is_vanta_endpoint(&current.host, current.port, self.applied_port)
            && !self.applied_host.is_empty()
            && current.host.eq_ignore_ascii_case(&self.applied_host);

        if still_ours {
            let target = self
                .baseline
                .as_ref()
                .map(ProxySnapshot::to_proxy)
                .unwrap_or_else(disabled_proxy);
            target
                .set_system_proxy()
                .map_err(|e| t!("platform.system_proxy.restoreSystemProxyFailed", e = e))?;
        }

        // The observed flag means "OS proxy points at Vanta", so it is false
        // even when the restored baseline is another enabled proxy.
        self.cached_observed = Some((Instant::now(), false));
        self.clear_ownership();
        Ok(())
    }

    /// Reconcile a persisted ownership record left by a crash or forced quit.
    ///
    /// Keeping the same active endpoint simply adopts it for this run. Any
    /// other state restores the baseline once, if the OS still points to the
    /// endpoint Vanta installed.
    pub fn recover_on_start(&mut self, keep_port: Option<u16>) -> Result<(), String> {
        if !self.enabled_by_app {
            return Ok(());
        }
        let current = Sysproxy::get_system_proxy()
            .map_err(|e| t!("platform.system_proxy.readSystemProxyUnverified", e = e))?;
        let still_ours = current.enable
            && is_vanta_endpoint(&current.host, current.port, self.applied_port)
            && current.host.eq_ignore_ascii_case(&self.applied_host);
        if !still_ours {
            self.clear_ownership();
            return Ok(());
        }
        if keep_port == Some(self.applied_port) {
            self.cached_observed = Some((Instant::now(), true));
            return Ok(());
        }
        self.restore_owned()
    }

    /// Whether Vanta currently owns the OS system proxy it previously applied.
    pub fn is_endpoint_owned(&self) -> bool {
        self.enabled_by_app
    }

    /// Read actual OS system proxy configuration (may spawn `networksetup` on macOS; call inside `spawn_blocking`).
    pub fn probe_os() -> Option<ObservedSystemProxy> {
        let current = Sysproxy::get_system_proxy().ok()?;
        Some(ObservedSystemProxy {
            enabled: current.enable,
            host: current.host,
            port: current.port,
        })
    }

    pub fn cached_observed(&self, max_age: Duration) -> Option<bool> {
        self.cached_observed.and_then(|(ts, val)| {
            if ts.elapsed() <= max_age {
                Some(val)
            } else {
                None
            }
        })
    }

    pub fn record_observed(&mut self, active: bool) {
        self.cached_observed = Some((Instant::now(), active));
    }

    pub fn invalidate_cache(&mut self) {
        self.cached_observed = None;
    }

    pub fn restore_on_exit(&mut self) {
        // Best effort: ownership stays on disk if the restore fails so the next
        // launch can retry instead of silently leaking a dead proxy endpoint.
        let _ = self.restore_owned();
    }

    /// Last-resort restore for exit paths that cannot acquire the manager lock
    /// in time: rebuild ownership from the persisted record and hand the OS
    /// proxy back. No-op when no ownership record exists.
    pub fn restore_persisted_on_exit(state_path: PathBuf) {
        let mut manager = Self::new(state_path);
        if manager.enabled_by_app {
            let _ = manager.restore_owned();
        }
    }
}

#[cfg(unix)]
fn set_private_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_private_permissions(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_state_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vanta-system-proxy-{label}-{}.json",
            uuid::Uuid::new_v4().simple()
        ))
    }

    #[test]
    fn restores_unmanaged_endpoint_only_when_it_still_matches() {
        let path = temp_state_path("restore");
        {
            let mut manager = SystemProxyManager::new(path.clone());
            manager.enabled_by_app = true;
            manager.applied_host = "127.0.0.1".to_string();
            manager.applied_port = 7897;
            manager.baseline = Some(ProxySnapshot {
                enable: true,
                host: "10.0.0.8".to_string(),
                port: 3128,
                bypass: "localhost".to_string(),
            });
            manager.persist_ownership();
        }

        let restored = SystemProxyManager::new(path.clone());
        assert!(restored.enabled_by_app);
        assert_eq!(restored.applied_port, 7897);
        assert_eq!(
            restored.baseline.as_ref().map(|p| p.port),
            Some(3128),
            "the pre-Vanta proxy must survive an app restart/crash"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn detects_only_enabled_local_vanta_endpoint() {
        let ours = ObservedSystemProxy {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port: 7897,
        };
        assert!(ours.matches_vanta(7897));
        assert!(!ours.matches_vanta(7898));
        assert!(!ObservedSystemProxy {
            enabled: false,
            ..ours.clone()
        }
        .matches_vanta(7897));
        assert!(!ObservedSystemProxy {
            host: "10.0.0.8".to_string(),
            ..ours
        }
        .matches_vanta(7897));
    }

    #[test]
    fn self_endpoint_is_not_saved_as_baseline() {
        let current = ProxySnapshot {
            enable: true,
            host: "127.0.0.1".to_string(),
            port: 7897,
            bypass: String::new(),
        };
        assert!(is_vanta_endpoint(&current.host, current.port, 7897));
        assert!(!is_vanta_endpoint("10.0.0.8", 3128, 7897));
        assert!(!is_vanta_endpoint(&current.host, current.port, 7890));
    }

    #[test]
    fn persisted_exit_restore_is_a_noop_without_ownership_record() {
        let path = temp_state_path("no-owner");
        // Must not touch the OS proxy when no record exists.
        SystemProxyManager::restore_persisted_on_exit(path.clone());
        assert!(!path.exists());
        assert!(owner_state_path(Path::new("/tmp")).ends_with(OWNER_FILE_NAME));
    }
}
