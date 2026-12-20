#[cfg(not(target_os = "macos"))]
use crate::t;
#[cfg(target_os = "macos")]
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Protocol version implemented by the bundled `vanta-service` helper.
/// Keep in sync with `SERVICE_VERSION` in `src/bin/vanta-service.rs`.
pub const SERVICE_PROTOCOL_VERSION: &str = "0.5.3";

/// Root-owned copy of the Mihomo core used by the privileged service.
/// The service never executes binaries from user-writable directories.
#[cfg(target_os = "macos")]
pub const INSTALLED_CORE_DIR: &str = "/Library/Application Support/Vanta/bin";
pub const INSTALLED_CORE_PATH: &str = "/Library/Application Support/Vanta/bin/mihomo";

/// Result of promoting a verified core binary to the root-owned service copy.
#[cfg_attr(all(not(target_os = "macos"), not(test)), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreReplaceOutcome {
    /// The root copy now holds the verified binary.
    Replaced,
    /// The administrator prompt was dismissed; nothing on disk was changed.
    Cancelled,
}

pub fn installed_core_path() -> std::path::PathBuf {
    std::path::PathBuf::from(INSTALLED_CORE_PATH)
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceResponse {
    pub ok: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub version: String,
    pub error: Option<String>,
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{CoreReplaceOutcome, ServiceResponse, INSTALLED_CORE_DIR, INSTALLED_CORE_PATH};
    use crate::t;
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    pub const SERVICE_LABEL: &str = "io.github.solarisbytes.vanta.service";
    pub const PLIST_PATH: &str =
        "/Library/LaunchDaemons/io.github.solarisbytes.vanta.service.plist";
    pub const INSTALL_DIR: &str = "/Library/Application Support/Vanta";
    pub const INSTALL_BIN_PATH: &str = "/Library/Application Support/Vanta/vanta-service";
    pub const SOCKET_PATH: &str = "/Library/Application Support/Vanta/service.sock";
    pub const POLICY_PATH: &str = "/Library/Application Support/Vanta/service-policy.json";
    pub const LOG_PATH: &str = "/Library/Application Support/Vanta/vanta-service.log";

    pub fn is_service_installed() -> bool {
        Path::new(PLIST_PATH).exists()
            && Path::new(INSTALL_BIN_PATH).exists()
            && Path::new(POLICY_PATH).exists()
    }

    pub fn send_request(payload: &serde_json::Value) -> Result<ServiceResponse, String> {
        // The root daemon has no UI context of its own; carry the active UI language
        // so its messages come back already localised.
        let mut payload = payload.clone();
        if let Some(object) = payload.as_object_mut() {
            object.insert(
                "language".to_string(),
                serde_json::Value::String(crate::core::i18n::language().code().to_string()),
            );
        }
        let mut stream = UnixStream::connect(SOCKET_PATH)
            .map_err(|e| t!("service.host.connectServiceFailed", e = e))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let body = serde_json::to_string(&payload)
            .map_err(|e| t!("service.host.serializeServiceRequestFailed", e = e))?;
        writeln!(stream, "{body}")
            .map_err(|e| t!("service.host.sendServiceRequestFailed", e = e))?;
        stream
            .flush()
            .map_err(|e| t!("service.host.flushServiceRequestFailed", e = e))?;

        let mut line = String::new();
        let mut reader = BufReader::new(&stream);
        reader
            .read_line(&mut line)
            .map_err(|e| t!("service.host.readServiceResponseFailed", e = e))?;

        serde_json::from_str::<ServiceResponse>(line.trim())
            .map_err(|e| t!("service.host.parseServiceResponseFailed", e = e))
    }

    pub fn is_service_available() -> bool {
        send_request(&serde_json::json!({ "cmd": "ping" }))
            .map(|r| r.ok)
            .unwrap_or(false)
    }

    /// Single round-trip probe used by `CoreManager::status`: returns
    /// `(service_available, mihomo_running, service_version)`.
    pub fn probe() -> (bool, bool, Option<String>) {
        match send_request(&serde_json::json!({ "cmd": "status" })) {
            Ok(resp) => (
                resp.ok,
                resp.ok && resp.running,
                resp.ok.then_some(resp.version),
            ),
            Err(_) => (false, false, None),
        }
    }

    pub fn service_start_mihomo(
        bin_path: &Path,
        config_dir: &Path,
        config_path: &Path,
        log_retention_days: u32,
    ) -> Result<u32, String> {
        let response = send_request(&serde_json::json!({
            "cmd": "start",
            "binPath": bin_path.to_string_lossy(),
            "configDir": config_dir.to_string_lossy(),
            "configPath": config_path.to_string_lossy(),
            "logRetentionDays": log_retention_days,
        }))?;
        if response.ok {
            Ok(response.pid.unwrap_or(0))
        } else {
            Err(response
                .error
                .unwrap_or_else(|| t!("service.host.serviceStartMihomoFailed")))
        }
    }

    pub fn service_stop_mihomo() -> Result<(), String> {
        if !Path::new(SOCKET_PATH).exists() {
            return Ok(());
        }
        let response = send_request(&serde_json::json!({ "cmd": "stop" }))?;
        if response.ok {
            Ok(())
        } else {
            Err(response
                .error
                .unwrap_or_else(|| t!("service.host.serviceStopMihomoFailed")))
        }
    }

    /// Replace the root-owned core the service executes with an already-verified
    /// binary, keeping the previous one as `.prev`.
    ///
    /// This is the only privileged step of a core update: the daemon itself stays
    /// installed and running, so no plist/socket churn is involved. `expected_sha`
    /// is the signed manifest's `binarySha256`; the post-copy hash guard re-checks
    /// the staged copy as root so a local process cannot swap it mid-copy.
    pub fn replace_installed_core(
        src_core: &Path,
        expected_sha: &str,
    ) -> Result<CoreReplaceOutcome, String> {
        ensure_not_group_world_writable(src_core)?;
        let shell_cmd = replace_installed_core_shell(src_core, expected_sha);
        match run_privileged_shell_outcome(&shell_cmd)? {
            PrivilegedOutcome::Ran => Ok(CoreReplaceOutcome::Replaced),
            PrivilegedOutcome::Cancelled => Ok(CoreReplaceOutcome::Cancelled),
        }
    }

    /// Privileged shell for `replace_installed_core`: copy to a root-owned temp name,
    /// re-hash as root, keep the old binary as `.prev`, then atomically swap it in.
    /// The daemon is intentionally left untouched.
    fn replace_installed_core_shell(src_core: &Path, expected_sha: &str) -> String {
        let src_q = shell_quote(&src_core.to_string_lossy());
        let tmp = format!("{INSTALLED_CORE_PATH}.new");
        let tmp_q = shell_quote(&tmp);
        let core_guard = shell_hash_guard(&tmp, expected_sha, &t!("service.host.coreLabel"));
        format!(
            "mkdir -p '{INSTALLED_CORE_DIR}' && \
             chown root:wheel '{INSTALLED_CORE_DIR}' && chmod 755 '{INSTALLED_CORE_DIR}' && \
             rm -f {tmp_q} && cp {src_q} {tmp_q} && {core_guard} && \
             (xattr -c {tmp_q} 2>/dev/null || true) && \
             (codesign --force --sign - {tmp_q} 2>/dev/null || true) && \
             chown root:wheel {tmp_q} && chmod 755 {tmp_q} && \
             (cp -p '{INSTALLED_CORE_PATH}' '{INSTALLED_CORE_PATH}.prev' 2>/dev/null || true) && \
             mv -f {tmp_q} '{INSTALLED_CORE_PATH}'"
        )
    }

    /// Put the previous root-owned core back after a failed update.
    pub fn rollback_installed_core() -> Result<(), String> {
        let prev = format!("{INSTALLED_CORE_PATH}.prev");
        if !Path::new(&prev).exists() {
            return Ok(());
        }
        let prev_q = shell_quote(&prev);
        let shell_cmd = format!(
            "mv -f {prev_q} '{INSTALLED_CORE_PATH}' && \
             chown root:wheel '{INSTALLED_CORE_PATH}' && \
             chmod 755 '{INSTALLED_CORE_PATH}'"
        );
        run_privileged_shell(&shell_cmd)
    }

    fn discover_or_build_service_binary() -> Result<PathBuf, String> {
        // Dev builds: always (re)build the helper first so a stale sibling binary
        // from an older checkout/protocol is never promoted to a root daemon.
        #[cfg(debug_assertions)]
        {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
            if manifest.is_file() {
                let status = Command::new("cargo")
                    .arg("build")
                    .arg("--manifest-path")
                    .arg(&manifest)
                    .arg("--bin")
                    .arg("vanta-service")
                    .status()
                    .map_err(|e| t!("service.host.buildServiceFailedDetail", e = e))?;
                if !status.success() {
                    return Err(t!("service.host.buildServiceFailed"));
                }
            }
        }

        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let sibling = dir.join("vanta-service");
                if sibling.is_file() {
                    return Ok(sibling);
                }
            }
        }

        #[cfg(debug_assertions)]
        {
            let fallback =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/vanta-service");
            if fallback.is_file() {
                return Ok(fallback);
            }
        }

        Err(t!("service.host.vantaServiceBinaryMissing"))
    }

    fn build_plist_xml() -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{SERVICE_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{INSTALL_BIN_PATH}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>{LOG_PATH}</string>
  <key>StandardErrorPath</key>
  <string>{LOG_PATH}</string>
</dict>
</plist>
"#
        )
    }

    fn run_privileged_shell(script: &str) -> Result<(), String> {
        match run_privileged_shell_outcome(script)? {
            PrivilegedOutcome::Ran => Ok(()),
            PrivilegedOutcome::Cancelled => Err(t!("service.host.adminAuthorizationCancelled")),
        }
    }

    enum PrivilegedOutcome {
        Ran,
        Cancelled,
    }

    fn run_privileged_shell_outcome(script: &str) -> Result<PrivilegedOutcome, String> {
        let escaped = script.replace('\\', "\\\\").replace('"', "\\\"");
        let apple_script = format!("do shell script \"{escaped}\" with administrator privileges");
        let output = Command::new("osascript")
            .arg("-e")
            .arg(&apple_script)
            .output()
            .map_err(|e| t!("service.host.macosAuthPromptFailed", e = e))?;

        if output.status.success() {
            Ok(PrivilegedOutcome::Ran)
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.contains("User canceled") || stderr.contains("-128") {
                Ok(PrivilegedOutcome::Cancelled)
            } else {
                Err(if stderr.is_empty() {
                    t!("service.host.adminAuthorizationFailed")
                } else {
                    stderr
                })
            }
        }
    }

    fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    fn build_service_policy(app_root: &Path) -> Result<String, String> {
        let owner_uid = unsafe { libc::geteuid() };
        let config_path = app_root.join("runtime.yaml");
        let policy = serde_json::json!({
            "ownerUid": owner_uid,
            "allowedBinRoots": [INSTALLED_CORE_DIR],
            "enforceRootOwner": true,
            "configDir": app_root.to_string_lossy(),
            "configPath": config_path.to_string_lossy(),
        });
        serde_json::to_string(&policy)
            .map_err(|e| t!("service.host.serializeServicePolicyFailed", e = e))
    }

    fn ensure_not_group_world_writable(path: &Path) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let meta =
            fs::metadata(path).map_err(|e| t!("service.host.readCoreMetadataFailed", e = e))?;
        if meta.permissions().mode() & 0o022 != 0 {
            return Err(t!("service.host.refuseWritableCore"));
        }
        Ok(())
    }

    /// Shell guard that verifies a copied file's SHA-256 as root before continuing.
    fn shell_hash_guard(dest: &str, expected: &str, label: &str) -> String {
        let failure = shell_quote(&t!("service.daemon.integrityCheckFailed", label = label));
        format!(
            "{{ [ \"$(/usr/bin/shasum -a 256 '{dest}' | /usr/bin/awk '{{print $1}}')\" = '{expected}' ] || \
             {{ rm -f '{dest}'; echo {failure} >&2; exit 1; }}; }}"
        )
    }

    /// Pick a core binary that is safe to promote to a root-owned executable.
    ///
    /// The managed (auto-updated) binary is only accepted when its SHA-256 matches
    /// the signed manifest's `binarySha256` for this platform (passed in by the
    /// caller; the user-writable `core-update.json` state is not trusted). Otherwise
    /// we fall back to the sidecar shipped inside the app bundle. Nothing is ever
    /// taken from PATH.
    fn resolve_verified_service_core(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
    ) -> Result<(PathBuf, String), String> {
        let managed = app_data_dir
            .join("bin")
            .join(crate::core::paths::sidecar_binary_name());
        if managed.is_file() {
            if let Some(expected) = trusted_binary_sha {
                let actual = crate::core::core_updater::sha256_file_hex(&managed)?;
                if !actual.eq_ignore_ascii_case(expected) {
                    return Err(t!("service.host.serviceCoreNotSigned"));
                }
                ensure_not_group_world_writable(&managed)?;
                return Ok((managed, actual));
            }
        }

        let bundled = crate::core::paths::discover_bundled_mihomo_binary()
            .ok_or_else(|| t!("service.host.noTrustedCoreForService"))?;
        ensure_not_group_world_writable(&bundled)?;
        let hash = crate::core::core_updater::sha256_file_hex(&bundled)?;
        Ok((bundled, hash))
    }

    /// Shell snippet that kills any core left behind by an earlier daemon. It is
    /// gated on a matching process so installs without an orphan do not pay a
    /// fixed sleep.
    fn orphan_core_cleanup_shell() -> String {
        format!(
            "(if /usr/bin/pgrep -f '^{INSTALLED_CORE_PATH}' >/dev/null 2>&1; then \
             /usr/bin/pkill -TERM -f '^{INSTALLED_CORE_PATH}' 2>/dev/null || true; \
             sleep 1; \
             /usr/bin/pkill -KILL -f '^{INSTALLED_CORE_PATH}' 2>/dev/null || true; \
             fi)"
        )
    }

    pub fn install_service(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
    ) -> Result<(), String> {
        let src_bin = discover_or_build_service_binary()?;
        let (src_core, core_hash) =
            resolve_verified_service_core(app_data_dir, trusted_binary_sha)?;
        let bin_hash = crate::core::core_updater::sha256_file_hex(&src_bin)?;
        let app_root = fs::canonicalize(app_data_dir)
            .map_err(|e| t!("service.host.resolveAppDataDirFailed", e = e))?;
        let policy_json = build_service_policy(&app_root)?;
        let plist_xml = build_plist_xml();

        let src_q = shell_quote(&src_bin.to_string_lossy());
        let core_q = shell_quote(&src_core.to_string_lossy());
        let policy_q = shell_quote(&policy_json);
        let plist_q = shell_quote(&plist_xml);
        // Re-hash the copied files as root before chown/chmod/launch so a local
        // process cannot swap the source between our check and the privileged copy.
        let bin_guard = shell_hash_guard(INSTALL_BIN_PATH, &bin_hash, "vanta-service");
        let core_guard = shell_hash_guard(
            INSTALLED_CORE_PATH,
            &core_hash,
            &t!("service.host.coreLabel"),
        );
        let core_cleanup = orphan_core_cleanup_shell();
        let shell_cmd = format!(
            "(launchctl bootout system/{SERVICE_LABEL} 2>/dev/null || true) && \
             {core_cleanup} && \
             rm -f '{INSTALL_BIN_PATH}' '{SOCKET_PATH}' '{POLICY_PATH}' && \
             mkdir -p '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             chown root:wheel '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             chmod 755 '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             cp {src_q} '{INSTALL_BIN_PATH}' && {bin_guard} && \
             (xattr -c '{INSTALL_BIN_PATH}' 2>/dev/null || true) && \
             (codesign --force --sign - '{INSTALL_BIN_PATH}' 2>/dev/null || true) && \
             chown root:wheel '{INSTALL_BIN_PATH}' && \
             chmod 755 '{INSTALL_BIN_PATH}' && \
             cp {core_q} '{INSTALLED_CORE_PATH}' && {core_guard} && \
             (xattr -c '{INSTALLED_CORE_PATH}' 2>/dev/null || true) && \
             (codesign --force --sign - '{INSTALLED_CORE_PATH}' 2>/dev/null || true) && \
             chown root:wheel '{INSTALLED_CORE_PATH}' && \
             chmod 755 '{INSTALLED_CORE_PATH}' && \
             printf '%s' {policy_q} > '{POLICY_PATH}' && \
             chown root:wheel '{POLICY_PATH}' && chmod 644 '{POLICY_PATH}' && \
             rm -f '{PLIST_PATH}' && \
             printf '%s' {plist_q} > '{PLIST_PATH}' && \
             chown root:wheel '{PLIST_PATH}' && \
             chmod 644 '{PLIST_PATH}' && \
             launchctl bootstrap system '{PLIST_PATH}'"
        );

        // Do not stop the running core before the privileged step: if the
        // authorization prompt is cancelled the old daemon should keep serving
        // instead of leaving TUN down. The new daemon's SIGTERM handler and the
        // shell cleanup above stop any orphaned core during the actual swap.
        run_privileged_shell(&shell_cmd)?;

        // Wait up to 3s for launchd to spawn vanta-service and bind the Unix socket
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if is_service_available() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        Err(t!("service.host.serviceNotResponding", LOG_PATH = LOG_PATH))
    }

    pub fn uninstall_service() -> Result<(), String> {
        let core_cleanup = orphan_core_cleanup_shell();
        let shell_cmd = format!(
            "(launchctl bootout system/{SERVICE_LABEL} 2>/dev/null || true) && \
             {core_cleanup} && \
             rm -f '{PLIST_PATH}' '{INSTALL_BIN_PATH}' \
                   '{SOCKET_PATH}' \
                   '{POLICY_PATH}' '{INSTALLED_CORE_PATH}' \
                   '{INSTALLED_CORE_PATH}.prev' '{INSTALLED_CORE_PATH}.new' \
                   '{INSTALL_DIR}/runtime.yaml' && \
             rm -rf '{INSTALL_DIR}/data' && \
             (rmdir '{INSTALLED_CORE_DIR}' 2>/dev/null || true)"
        );
        run_privileged_shell(&shell_cmd)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn temp_dir(tag: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!(
                "vanta-service-test-{tag}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        #[test]
        fn hash_guard_checks_copied_file_before_continuing() {
            let guard = shell_hash_guard(INSTALLED_CORE_PATH, "abc123", "Mihomo 内核");
            assert!(guard.contains("/usr/bin/shasum -a 256"));
            assert!(guard.contains(INSTALLED_CORE_PATH));
            assert!(guard.contains("= 'abc123'"));
            assert!(guard.contains("Mihomo 内核 完整性校验失败"));
            assert!(guard.contains("exit 1"));
        }

        #[test]
        fn orphan_core_cleanup_is_gated_and_anchored_to_installed_core() {
            let script = orphan_core_cleanup_shell();
            assert!(script.contains(&format!("/usr/bin/pgrep -f '^{INSTALLED_CORE_PATH}'")));
            assert!(script.contains("then"));
            assert!(script.contains("pkill -KILL"));
        }

        #[test]
        fn replace_installed_core_swaps_atomically_without_touching_the_daemon() {
            let script = replace_installed_core_shell(Path::new("/tmp/staged-core"), "abc123");
            // Verified as root after the copy, then swapped in by rename.
            assert!(script.contains("/tmp/staged-core"));
            assert!(script.contains(&format!("{INSTALLED_CORE_PATH}.new")));
            assert!(script.contains(&format!("'{}'", INSTALLED_CORE_PATH)));
            assert!(script.contains(&format!("{INSTALLED_CORE_PATH}.prev")));
            assert!(script.contains("= 'abc123'"));
            assert!(script.contains(&format!(
                "mv -f '{INSTALLED_CORE_PATH}.new' '{INSTALLED_CORE_PATH}'"
            )));
            assert!(script.contains("chown root:wheel"));
            // A core-only update must not bounce the launchd daemon.
            assert!(!script.contains("launchctl"));
            assert!(!script.contains(&format!("rm -f '{}'", INSTALLED_CORE_PATH)));
        }

        #[cfg(unix)]
        #[test]
        fn rejects_group_or_world_writable_core() {
            use std::os::unix::fs::PermissionsExt;
            let dir = temp_dir("perms");
            let file = dir.join("mihomo");
            fs::write(&file, b"fake").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(ensure_not_group_world_writable(&file).is_ok());
            fs::set_permissions(&file, fs::Permissions::from_mode(0o775)).unwrap();
            assert!(ensure_not_group_world_writable(&file).is_err());
            fs::set_permissions(&file, fs::Permissions::from_mode(0o757)).unwrap();
            assert!(ensure_not_group_world_writable(&file).is_err());
            let _ = fs::remove_dir_all(&dir);
        }

        #[cfg(unix)]
        #[test]
        fn accepts_managed_core_matching_signed_manifest_hash() {
            use std::os::unix::fs::PermissionsExt;
            let dir = temp_dir("managed");
            let bin_dir = dir.join("bin");
            fs::create_dir_all(&bin_dir).unwrap();
            let managed = bin_dir.join(crate::core::paths::sidecar_binary_name());
            fs::write(&managed, b"verified-core").unwrap();
            fs::set_permissions(&managed, fs::Permissions::from_mode(0o755)).unwrap();
            let expected = crate::core::core_updater::sha256_file_hex(&managed).unwrap();
            let (path, hash) = resolve_verified_service_core(&dir, Some(&expected)).unwrap();
            assert_eq!(path, managed);
            assert_eq!(hash, expected);

            let err = resolve_verified_service_core(&dir, Some(&"0".repeat(64))).unwrap_err();
            assert!(err.contains("签名清单不一致"), "{err}");
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

pub fn is_service_installed() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::is_service_installed()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn probe() -> (bool, bool, Option<String>) {
    #[cfg(target_os = "macos")]
    {
        macos::probe()
    }
    #[cfg(not(target_os = "macos"))]
    {
        (false, false, None)
    }
}

/// True when a probe response comes from a daemon speaking this app's protocol.
pub fn protocol_compatible(available: bool, version: Option<&str>) -> bool {
    available && version == Some(SERVICE_PROTOCOL_VERSION)
}

pub fn service_start_mihomo(
    bin_path: &Path,
    config_dir: &Path,
    config_path: &Path,
    log_retention_days: u32,
) -> Result<u32, String> {
    #[cfg(target_os = "macos")]
    {
        macos::service_start_mihomo(bin_path, config_dir, config_path, log_retention_days)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (bin_path, config_dir, config_path, log_retention_days);
        Err(t!("service.host.serviceModeNotImplemented"))
    }
}

pub fn service_stop_mihomo() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::service_stop_mihomo()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

pub fn replace_installed_core(
    src_core: &Path,
    expected_sha: &str,
) -> Result<CoreReplaceOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        macos::replace_installed_core(src_core, expected_sha)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (src_core, expected_sha);
        Err(t!("service.host.serviceModeNotImplemented"))
    }
}

pub fn rollback_installed_core() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::rollback_installed_core()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

pub fn install_service(
    app_data_dir: &Path,
    trusted_binary_sha: Option<&str>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::install_service(app_data_dir, trusted_binary_sha)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app_data_dir, trusted_binary_sha);
        Err(t!("service.host.serviceModeInstallUnsupported"))
    }
}

pub fn uninstall_service() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::uninstall_service()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(t!("service.host.serviceModeUninstallUnsupported"))
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::{protocol_compatible, SERVICE_PROTOCOL_VERSION};

    #[test]
    fn only_matching_protocol_daemons_are_reusable() {
        assert!(protocol_compatible(true, Some(SERVICE_PROTOCOL_VERSION)));
        assert!(!protocol_compatible(true, Some("0.5.0")));
        assert!(!protocol_compatible(true, Some("0.5.1")));
        assert!(!protocol_compatible(true, Some("0.5.2")));
        assert!(!protocol_compatible(true, None));
        assert!(!protocol_compatible(false, Some(SERVICE_PROTOCOL_VERSION)));
    }
}
