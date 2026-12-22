use crate::t;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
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

/// Decide what to keep as the pre-Vanta baseline from a read of the current OS
/// proxy. A read failure must fail closed: turning it into `None` would make a
/// later restore write "disabled" over a pre-existing user/external proxy.
fn baseline_from_current(
    current: Result<ProxySnapshot, String>,
    port: u16,
) -> Result<Option<ProxySnapshot>, String> {
    let current =
        current.map_err(|e| t!("platform.system_proxy.readCurrentSystemProxyFailed", e = e))?;
    // Ignore a leftover endpoint that already points to this Vanta listener
    // (for example after a crash that lost the ownership state file): treating
    // it as the baseline would restore Vanta on exit.
    if current.enable && is_vanta_endpoint(&current.host, current.port, port) {
        Ok(None)
    } else {
        Ok(Some(current))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnershipRecord {
    baseline: Option<ProxySnapshot>,
    applied_host: String,
    applied_port: u16,
}

#[derive(Debug, Clone)]
struct OwnershipState {
    enabled_by_app: bool,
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

    fn persist_ownership(&self) -> Result<(), String> {
        let Some(path) = &self.state_path else {
            return Ok(());
        };
        if !self.enabled_by_app {
            return remove_state_file(path);
        }
        let record = OwnershipRecord {
            baseline: self.baseline.clone(),
            applied_host: self.applied_host.clone(),
            applied_port: self.applied_port,
        };
        let serialized = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        let temp_path = path.with_extension("json.tmp");
        if let Err(e) = write_private_synced(&temp_path, &serialized) {
            let _ = fs::remove_file(&temp_path);
            return Err(t!(
                "geodata.writeFileFailed",
                name = path.display().to_string(),
                e = e
            ));
        }
        if let Err(e) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(t!(
                "geodata.writeFileFailed",
                name = path.display().to_string(),
                e = e
            ));
        }
        // Best effort: make the rename itself durable.
        if let Some(parent) = path.parent() {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }

    fn clear_ownership(&mut self) -> Result<(), String> {
        if let Some(path) = &self.state_path {
            remove_state_file(path)?;
        }
        self.enabled_by_app = false;
        self.baseline = None;
        self.applied_host.clear();
        self.applied_port = 0;
        Ok(())
    }

    fn ownership_state(&self) -> OwnershipState {
        OwnershipState {
            enabled_by_app: self.enabled_by_app,
            baseline: self.baseline.clone(),
            applied_host: self.applied_host.clone(),
            applied_port: self.applied_port,
        }
    }

    fn restore_ownership(&mut self, previous: OwnershipState) {
        self.enabled_by_app = previous.enabled_by_app;
        self.baseline = previous.baseline;
        self.applied_host = previous.applied_host;
        self.applied_port = previous.applied_port;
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

        self.apply_enable(
            port,
            bypass_list,
            || {
                Sysproxy::get_system_proxy()
                    .map(|current| ProxySnapshot::from_proxy(&current))
                    .map_err(|e| e.to_string())
            },
            |proxy| proxy.set_system_proxy().map_err(|e| e.to_string()),
        )
    }

    fn apply_enable<ReadCurrent, SetProxy>(
        &mut self,
        port: u16,
        bypass_list: &str,
        read_current: ReadCurrent,
        set_system_proxy: SetProxy,
    ) -> Result<(), String>
    where
        ReadCurrent: FnOnce() -> Result<ProxySnapshot, String>,
        SetProxy: FnOnce(&Sysproxy) -> Result<(), String>,
    {
        let previous = self.ownership_state();

        if !self.enabled_by_app {
            self.baseline = baseline_from_current(read_current(), port)?;
        }

        let proxy = Sysproxy {
            enable: true,
            host: "127.0.0.1".to_string(),
            port,
            bypass: bypass_list.to_string(),
        };

        // Persist the ownership intent before touching the OS so a crash right
        // after the write still leaves a durable record to restore from.
        self.enabled_by_app = true;
        self.applied_host = "127.0.0.1".to_string();
        self.applied_port = port;
        if let Err(error) = self.persist_ownership() {
            self.restore_ownership(previous);
            return Err(error);
        }

        if let Err(e) = set_system_proxy(&proxy) {
            self.restore_ownership(previous);
            return match self.persist_ownership() {
                Ok(()) => Err(t!("platform.system_proxy.setSystemProxyFailed", e = e)),
                Err(rollback_error) => Err(t!(
                    "platform.system_proxy.setSystemProxyFailed",
                    e = format!("{e}; {rollback_error}")
                )),
            };
        }

        self.cached_observed = Some((Instant::now(), true));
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
        self.clear_ownership()?;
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
            self.clear_ownership()?;
            return Ok(());
        }
        if keep_port == Some(self.applied_port) {
            self.cached_observed = Some((Instant::now(), true));
            return Ok(());
        }
        self.restore_owned()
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

fn remove_state_file(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(t!(
            "geodata.writeFileFailed",
            name = path.display().to_string(),
            e = e
        )),
    }
}

/// Write the ownership record with private permissions and flush it to disk so
/// the following rename cannot publish an empty/partial file.
fn write_private_synced(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    set_private_permissions(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(unix)]
fn set_private_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_private_permissions(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_state_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vanta-system-proxy-{label}-{}.json",
            uuid::Uuid::new_v4().simple()
        ))
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vanta-system-proxy-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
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
            manager.persist_ownership().expect("persist ownership");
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

    #[test]
    fn baseline_read_failure_is_propagated_instead_of_becoming_none() {
        let error = baseline_from_current(Err("os read failed".to_string()), 7897)
            .expect_err("a read failure must fail closed, not become baseline=None");
        assert!(
            error.contains("os read failed"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn baseline_ignores_leftover_vanta_endpoint_but_keeps_external_proxy() {
        let leftover = ProxySnapshot {
            enable: true,
            host: "127.0.0.1".to_string(),
            port: 7897,
            bypass: String::new(),
        };
        assert_eq!(
            baseline_from_current(Ok(leftover), 7897).expect("read succeeded"),
            None,
            "a leftover endpoint pointing at Vanta must not become the baseline"
        );

        let external = ProxySnapshot {
            enable: true,
            host: "10.0.0.8".to_string(),
            port: 3128,
            bypass: "localhost".to_string(),
        };
        assert_eq!(
            baseline_from_current(Ok(external.clone()), 7897).expect("read succeeded"),
            Some(external)
        );
    }

    #[test]
    fn apply_persists_ownership_before_writing_os_proxy() {
        let path = temp_state_path("order");
        let mut manager = SystemProxyManager::new(path.clone());
        let observed = ProxySnapshot {
            enable: true,
            host: "10.0.0.8".to_string(),
            port: 3128,
            bypass: "localhost".to_string(),
        };
        let mut saw_intent = false;
        manager
            .apply_enable(
                7897,
                "localhost",
                || Ok(observed.clone()),
                |proxy| {
                    let raw = fs::read_to_string(&path)
                        .expect("ownership intent must be persisted before the OS write");
                    let record: OwnershipRecord =
                        serde_json::from_str(&raw).expect("valid ownership record");
                    assert_eq!(record.applied_host, "127.0.0.1");
                    assert_eq!(record.applied_port, 7897);
                    assert_eq!(record.baseline.as_ref(), Some(&observed));
                    assert!(proxy.enable);
                    assert_eq!(proxy.host, "127.0.0.1");
                    assert_eq!(proxy.port, 7897);
                    assert_eq!(proxy.bypass, "localhost");
                    saw_intent = true;
                    Ok(())
                },
            )
            .expect("apply succeeds");
        assert!(saw_intent);
        assert!(manager.enabled_by_app);
        assert_eq!(manager.applied_port, 7897);
        assert_eq!(manager.baseline, Some(observed));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn apply_with_unwritable_state_path_fails_before_os_write() {
        let dir = temp_dir("unwritable");
        let blocker = dir.join("blocker");
        fs::write(&blocker, b"not a directory").expect("write blocker");
        let path = blocker.join(OWNER_FILE_NAME);
        let mut manager = SystemProxyManager::new(path);
        let mut write_called = false;
        let error = manager
            .apply_enable(
                7897,
                "",
                || {
                    Ok(ProxySnapshot {
                        enable: true,
                        host: "10.0.0.8".to_string(),
                        port: 3128,
                        bypass: String::new(),
                    })
                },
                |_| {
                    write_called = true;
                    Ok(())
                },
            )
            .expect_err("unwritable state path must fail apply");
        assert!(!error.is_empty());
        assert!(
            !write_called,
            "the OS proxy must not be written when ownership cannot be persisted"
        );
        assert!(!manager.enabled_by_app);
        assert!(
            manager.baseline.is_none(),
            "failed apply must restore the previous in-memory ownership"
        );
        assert!(manager.applied_host.is_empty());
        assert_eq!(manager.applied_port, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_persist_failure_keeps_previous_ownership_without_os_write() {
        let dir = temp_dir("owned-unwritable");
        let blocker = dir.join("blocker");
        fs::write(&blocker, b"not a directory").expect("write blocker");
        let path = blocker.join(OWNER_FILE_NAME);
        let mut manager = SystemProxyManager::new(path);
        manager.enabled_by_app = true;
        manager.applied_host = "127.0.0.1".to_string();
        manager.applied_port = 7897;
        manager.baseline = Some(ProxySnapshot {
            enable: true,
            host: "10.0.0.8".to_string(),
            port: 3128,
            bypass: "localhost".to_string(),
        });
        let mut write_called = false;
        let error = manager
            .apply_enable(
                7898,
                "",
                || panic!("already owned: the baseline must not be re-read"),
                |_| {
                    write_called = true;
                    Ok(())
                },
            )
            .expect_err("persist failure must propagate");
        assert!(!error.is_empty());
        assert!(
            !write_called,
            "the OS proxy must not change on persist failure"
        );
        assert!(manager.enabled_by_app);
        assert_eq!(manager.applied_host, "127.0.0.1");
        assert_eq!(manager.applied_port, 7897);
        assert_eq!(manager.baseline.as_ref().map(|b| b.port), Some(3128));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_os_write_failure_rolls_back_ownership_record() {
        let path = temp_state_path("rollback");
        let mut manager = SystemProxyManager::new(path.clone());
        let error = manager
            .apply_enable(
                7897,
                "",
                || {
                    Ok(ProxySnapshot {
                        enable: true,
                        host: "10.0.0.8".to_string(),
                        port: 3128,
                        bypass: String::new(),
                    })
                },
                |_| {
                    assert!(
                        path.exists(),
                        "ownership intent must be on disk before the OS write"
                    );
                    Err("set failed".to_string())
                },
            )
            .expect_err("OS write failure must propagate");
        assert!(error.contains("set failed"), "unexpected error: {error}");
        assert!(
            !path.exists(),
            "rolling back to no previous ownership must remove the record"
        );
        assert!(!manager.enabled_by_app);
        assert!(manager.baseline.is_none());
        assert!(manager.applied_host.is_empty());
        assert_eq!(manager.applied_port, 0);
    }

    #[test]
    fn clear_ownership_propagates_removal_failure_and_keeps_in_memory_state() {
        let path = temp_state_path("clear-fail");
        fs::create_dir_all(&path).expect("create directory at state path");
        let mut manager = SystemProxyManager::new(path.clone());
        manager.enabled_by_app = true;
        manager.applied_host = "127.0.0.1".to_string();
        manager.applied_port = 7897;
        let error = manager
            .clear_ownership()
            .expect_err("removal failure must propagate");
        assert!(!error.is_empty());
        assert!(manager.enabled_by_app);
        assert_eq!(manager.applied_port, 7897);
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn persist_ownership_cleans_temp_file_when_rename_fails() {
        let dir = temp_dir("rename-fail");
        let state_path = dir.join(OWNER_FILE_NAME);
        fs::create_dir_all(state_path.join("keep")).expect("create directory at state path");
        let mut manager = SystemProxyManager::new(state_path.clone());
        manager.enabled_by_app = true;
        manager.applied_host = "127.0.0.1".to_string();
        manager.applied_port = 7897;
        let error = manager
            .persist_ownership()
            .expect_err("rename onto a directory must fail");
        assert!(!error.is_empty());
        assert!(state_path.is_dir());
        assert!(
            !dir.join("system-proxy-owner.json.tmp").exists(),
            "temporary file must be cleaned up after a failed rename"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn persisted_ownership_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_state_path("perms");
        let mut manager = SystemProxyManager::new(path.clone());
        manager.enabled_by_app = true;
        manager.applied_host = "127.0.0.1".to_string();
        manager.applied_port = 7897;
        manager.persist_ownership().expect("persist ownership");
        let mode = fs::metadata(&path)
            .expect("state file exists")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_file(path);
    }
}
