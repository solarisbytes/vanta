#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use crate::t;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Protocol version implemented by the bundled `vanta-service` helper.
/// Keep in sync with `SERVICE_VERSION` in `src/bin/vanta-service.rs`.
pub const SERVICE_PROTOCOL_VERSION: &str = "0.5.4";

/// True when privileged TUN service mode is supported on this platform and the
/// required OS facilities are actually available at runtime.
pub fn is_supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        true
    }
    #[cfg(target_os = "linux")]
    {
        use std::sync::OnceLock;
        static SUPPORTED: OnceLock<bool> = OnceLock::new();
        *SUPPORTED.get_or_init(linux::probe_tun_support)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

/// Root-owned copy of the Mihomo core used by the privileged service.
/// The service never executes binaries from user-writable directories.
#[cfg(target_os = "macos")]
pub const INSTALLED_CORE_DIR: &str = "/Library/Application Support/Vanta/bin";
#[cfg(target_os = "macos")]
pub const INSTALLED_CORE_PATH: &str = "/Library/Application Support/Vanta/bin/mihomo";

#[cfg(target_os = "linux")]
pub const INSTALLED_CORE_PATH: &str = "/var/lib/vanta/bin/mihomo";

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub const INSTALLED_CORE_PATH: &str = "/Library/Application Support/Vanta/bin/mihomo";

pub fn installed_core_path() -> std::path::PathBuf {
    std::path::PathBuf::from(INSTALLED_CORE_PATH)
}

/// Root-owned Mihomo home directory passed to the daemon's `-d` flag.
#[cfg(target_os = "macos")]
pub const SERVICE_ROOT_DATA_DIR: &str = "/Library/Application Support/Vanta/data";
#[cfg(target_os = "linux")]
pub const SERVICE_ROOT_DATA_DIR: &str = "/var/lib/vanta/data";
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub const SERVICE_ROOT_DATA_DIR: &str = "/var/lib/vanta/data";

/// Sanitized root runtime config. It lives inside the root `-d` home so Mihomo's
/// controller accepts it as a `/configs` reload path under TUN (hot reload).
pub fn root_runtime_path() -> std::path::PathBuf {
    std::path::PathBuf::from(SERVICE_ROOT_DATA_DIR).join("runtime.yaml")
}

/// How the privileged installer authenticated the `vanta-service` helper source
/// before reading, hashing, or passing it to an authorization prompt.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServiceSourceTrust {
    RootOwned,
    PinnedAppleTeam,
    #[cfg(target_os = "macos")]
    RunningBundle,
    Untrusted,
}

/// Pure trust decision over already-collected filesystem / codesign facts.
///
/// Tests exercise every branch without needing root or a real Apple signature.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn decide_service_source_trust(
    is_regular_nonsymlink: bool,
    uid: u32,
    mode: u32,
    ancestors_root_owned_not_writable: bool,
    pinned_apple_team_signature_ok: bool,
) -> ServiceSourceTrust {
    if is_regular_nonsymlink && uid == 0 && mode & 0o022 == 0 && ancestors_root_owned_not_writable {
        ServiceSourceTrust::RootOwned
    } else if is_regular_nonsymlink && pinned_apple_team_signature_ok {
        ServiceSourceTrust::PinnedAppleTeam
    } else {
        ServiceSourceTrust::Untrusted
    }
}

/// Filesystem trust facts shared by the macOS and Linux hosts.
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod trusted_source {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    /// `(is_regular_nonsymlink, uid, mode)` for `path` without following symlinks.
    pub fn file_identity(path: &Path) -> (bool, u32, u32) {
        match fs::symlink_metadata(path) {
            Ok(meta) => (meta.file_type().is_file(), meta.uid(), meta.mode()),
            Err(_) => (false, u32::MAX, 0),
        }
    }

    /// True when every ancestor directory of `path` (resolved through symlinks so
    /// e.g. `/tmp` -> `/private/tmp` is checked) up to the filesystem root is
    /// owned by root and not group/world writable.
    pub fn ancestors_root_owned_and_locked(path: &Path) -> bool {
        let Ok(canonical) = fs::canonicalize(path) else {
            return false;
        };
        let mut cursor = canonical.parent();
        while let Some(dir) = cursor {
            let Ok(meta) = fs::metadata(dir) else {
                return false;
            };
            if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
                return false;
            }
            cursor = dir.parent();
        }
        true
    }
}

/// Core verification shared by both privileged hosts.
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod trusted_core {
    use crate::t;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    pub fn ensure_not_group_world_writable(path: &Path) -> Result<(), String> {
        let meta =
            fs::metadata(path).map_err(|e| t!("service.host.readCoreMetadataFailed", e = e))?;
        if meta.permissions().mode() & 0o022 != 0 {
            return Err(t!("service.host.refuseWritableCore"));
        }
        Ok(())
    }

    /// Compare the bundled sidecar's SHA-256 with the hash `build.rs` embedded at
    /// compile time. An empty expected hash disables the bundled fallback.
    pub fn verify_bundled_core_hash_against(
        actual_hex: &str,
        expected_hex: &str,
    ) -> Result<(), String> {
        if expected_hex.is_empty() {
            return Err(t!("service.host.bundledCoreHashMissing"));
        }
        if !actual_hex.eq_ignore_ascii_case(expected_hex) {
            return Err(t!("service.host.bundledCoreHashMismatch"));
        }
        Ok(())
    }

    pub fn verify_bundled_core_hash(actual_hex: &str) -> Result<(), String> {
        let expected = option_env!("VANTA_BUNDLED_CORE_SHA256").unwrap_or("");
        verify_bundled_core_hash_against(actual_hex, expected)
    }

    /// Pick a core binary that is safe to promote to a root-owned executable.
    ///
    /// The managed (auto-updated) binary is only accepted when its SHA-256 matches
    /// the signed manifest's `binarySha256` for this platform (passed in by the
    /// caller; the user-writable `core-update.json` state is not trusted). Otherwise
    /// we fall back to the bundled sidecar, whose bytes must match the hash pinned
    /// at build time. Nothing is ever taken from PATH.
    pub fn resolve_verified_service_core(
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
        verify_bundled_core_hash(&hash)?;
        Ok((bundled, hash))
    }

    /// Hash of the `.prev` core backup, or a localized error when it is missing
    /// or not a regular file (symlinks are refused).
    pub fn rollback_core_hash(prev: &Path) -> Result<String, String> {
        let meta =
            fs::symlink_metadata(prev).map_err(|_| t!("service.host.noPreviousCoreForRollback"))?;
        if !meta.file_type().is_file() {
            return Err(t!("service.host.noPreviousCoreForRollback"));
        }
        crate::core::core_updater::sha256_file_hex(prev)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn bundled_core_hash_must_be_pinned_and_match() {
            let wrong = "0".repeat(64);
            assert!(verify_bundled_core_hash_against(&wrong, "").is_err());
            assert!(verify_bundled_core_hash_against(&wrong, &"1".repeat(64)).is_err());
            let matching = "ABCDEF".to_string();
            assert!(
                verify_bundled_core_hash_against(&matching.to_ascii_lowercase(), &matching).is_ok()
            );
        }

        #[test]
        fn compiled_bundled_hash_matches_the_workspace_sidecar_when_present() {
            let expected = option_env!("VANTA_BUNDLED_CORE_SHA256").unwrap_or("");
            let bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("binaries")
                .join(crate::core::paths::sidecar_binary_name());
            if !expected.is_empty() {
                assert!(
                    bundled.is_file(),
                    "build.rs pinned a hash but the sidecar is missing"
                );
                let actual = crate::core::core_updater::sha256_file_hex(&bundled).unwrap();
                assert!(
                    verify_bundled_core_hash(&actual).is_ok(),
                    "{actual} != {expected}"
                );
            }
            // A mismatching sidecar (or an empty build-time pin) is always rejected.
            assert!(verify_bundled_core_hash(&"0".repeat(64)).is_err());
        }

        #[cfg(unix)]
        #[test]
        fn rollback_hash_requires_a_regular_previous_core_file() {
            let dir = std::env::temp_dir().join(format!(
                "vanta-rollback-test-{}",
                uuid::Uuid::new_v4().simple()
            ));
            fs::create_dir_all(&dir).unwrap();
            let missing = dir.join("missing.prev");
            assert!(rollback_core_hash(&missing).is_err());
            let real = dir.join("real.prev");
            fs::write(&real, b"previous-core").unwrap();
            let hash = rollback_core_hash(&real).unwrap();
            assert_eq!(
                hash,
                crate::core::core_updater::sha256_file_hex(&real).unwrap()
            );
            let link = dir.join("link.prev");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(rollback_core_hash(&link).is_err());
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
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
    use super::trusted_core::{
        ensure_not_group_world_writable, resolve_verified_service_core, rollback_core_hash,
    };
    use super::trusted_source;
    use super::{decide_service_source_trust, ServiceResponse, ServiceSourceTrust};
    use super::{INSTALLED_CORE_DIR, INSTALLED_CORE_PATH};
    use crate::t;
    use std::ffi::OsStr;
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::MetadataExt;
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
    pub fn replace_installed_core(src_core: &Path, expected_sha: &str) -> Result<(), String> {
        ensure_not_group_world_writable(src_core)?;
        let shell_cmd = replace_installed_core_shell(src_core, expected_sha);
        map_core_replace_outcome(run_privileged_shell_outcome(&shell_cmd)?)
    }

    fn map_core_replace_outcome(outcome: PrivilegedOutcome) -> Result<(), String> {
        match outcome {
            PrivilegedOutcome::Ran => Ok(()),
            PrivilegedOutcome::Cancelled => Err(t!("service.host.coreUpdateCancelled")),
        }
    }

    /// Privileged shell for `replace_installed_core`: copy to a root-owned temp name,
    /// re-hash as root, keep the old binary as `.prev` (verified by hash), then
    /// atomically swap it in. The daemon is intentionally left untouched.
    fn replace_installed_core_shell(src_core: &Path, expected_sha: &str) -> String {
        let src_q = shell_quote(&src_core.to_string_lossy());
        let tmp = format!("{INSTALLED_CORE_PATH}.new");
        let tmp_q = shell_quote(&tmp);
        let core_q = shell_quote(INSTALLED_CORE_PATH);
        let prev_q = shell_quote(&format!("{INSTALLED_CORE_PATH}.prev"));
        let core_guard = shell_hash_guard(&tmp, expected_sha, &t!("service.host.coreLabel"));
        let backup_failure = shell_quote(&t!("service.host.coreBackupFailed"));
        format!(
            "mkdir -p '{INSTALLED_CORE_DIR}' && \
             chown root:wheel '{INSTALLED_CORE_DIR}' && chmod 755 '{INSTALLED_CORE_DIR}' && \
             rm -f {tmp_q} && cp {src_q} {tmp_q} && {core_guard} && \
             (xattr -c {tmp_q} 2>/dev/null || true) && \
             chown root:wheel {tmp_q} && chmod 755 {tmp_q} && \
             if [ -f {core_q} ]; then \
               rm -f {prev_q} && cp -p {core_q} {prev_q} && [ -f {prev_q} ] && \
               [ \"$(/usr/bin/shasum -a 256 {core_q} | /usr/bin/awk '{{print $1}}')\" = \
                 \"$(/usr/bin/shasum -a 256 {prev_q} | /usr/bin/awk '{{print $1}}')\" ] \
               || {{ echo {backup_failure} >&2; exit 1; }}; \
             else rm -f {prev_q}; fi && \
             mv -f {tmp_q} {core_q}"
        )
    }

    /// Put the previous root-owned core back after a failed update. A missing or
    /// unreadable `.prev` is an error, never a silent success.
    pub fn rollback_installed_core() -> Result<(), String> {
        let prev = format!("{INSTALLED_CORE_PATH}.prev");
        let prev_hash = rollback_core_hash(Path::new(&prev))?;
        run_privileged_shell(&rollback_installed_core_shell(Path::new(&prev), &prev_hash))
    }

    /// Privileged shell that restores `.prev` over the installed core and verifies
    /// the restored bytes, ownership and mode.
    fn rollback_installed_core_shell(prev: &Path, expected_sha: &str) -> String {
        let prev_q = shell_quote(&prev.to_string_lossy());
        let core_q = shell_quote(INSTALLED_CORE_PATH);
        let verify = shell_hash_check(
            INSTALLED_CORE_PATH,
            expected_sha,
            &t!("service.host.coreLabel"),
        );
        format!(
            "mv -f {prev_q} {core_q} && \
             chown root:wheel {core_q} && \
             chmod 755 {core_q} && {verify}"
        )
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

        let allow_unsigned_debug = debug_unsigned_source_allowed();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let sibling = dir.join("vanta-service");
                if sibling.is_file() {
                    // Verify trust before the helper is hashed or promoted to root.
                    verify_service_source_trust(&sibling, allow_unsigned_debug)?;
                    return Ok(sibling);
                }
            }
        }

        #[cfg(debug_assertions)]
        {
            let fallback =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/vanta-service");
            if fallback.is_file() {
                verify_service_source_trust(&fallback, allow_unsigned_debug)?;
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

    #[cfg(test)]
    static PRIVILEGED_SHELL_CALLS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);

    fn run_privileged_shell_outcome(script: &str) -> Result<PrivilegedOutcome, String> {
        #[cfg(test)]
        {
            let _ = script;
            PRIVILEGED_SHELL_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return Err("test harness: privileged shell execution disabled".to_string());
        }
        #[cfg(not(test))]
        {
            let escaped = script.replace('\\', "\\\\").replace('"', "\\\"");
            let apple_script =
                format!("do shell script \"{escaped}\" with administrator privileges");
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

    /// Shell guard that verifies a copied file's SHA-256 as root before continuing.
    fn shell_hash_guard(dest: &str, expected: &str, label: &str) -> String {
        let failure = shell_quote(&t!("service.daemon.integrityCheckFailed", label = label));
        format!(
            "{{ [ \"$(/usr/bin/shasum -a 256 '{dest}' | /usr/bin/awk '{{print $1}}')\" = '{expected}' ] || \
             {{ rm -f '{dest}'; echo {failure} >&2; exit 1; }}; }}"
        )
    }

    /// Hash check without deleting the target (used when verifying a rollback).
    fn shell_hash_check(dest: &str, expected: &str, label: &str) -> String {
        let failure = shell_quote(&t!("service.daemon.integrityCheckFailed", label = label));
        format!(
            "{{ [ \"$(/usr/bin/shasum -a 256 '{dest}' | /usr/bin/awk '{{print $1}}')\" = '{expected}' ] || \
             {{ echo {failure} >&2; exit 1; }}; }}"
        )
    }

    fn validated_pinned_team(raw: &str) -> Option<&str> {
        let team = raw.trim();
        if team.is_empty() || !team.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            None
        } else {
            Some(team)
        }
    }

    /// The Apple team is a compile-time pin (forwarded by `build.rs`). A runtime
    /// environment variable can never widen what is accepted here.
    fn pinned_apple_team_id() -> Option<&'static str> {
        validated_pinned_team(option_env!("VANTA_APPLE_TEAM_ID").unwrap_or(""))
    }

    fn codesign_requirement(team: &str) -> String {
        format!("anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")
    }

    /// Invoke codesign directly (no shell) to verify `path` against the pinned team.
    fn codesign_verifies_pinned_team(path: &Path, team: &str) -> bool {
        Command::new("/usr/bin/codesign")
            .arg("--verify")
            .arg("--strict")
            .arg(format!("-R={}", codesign_requirement(team)))
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn enclosing_app_bundle(path: &Path) -> Option<PathBuf> {
        let canonical = fs::canonicalize(path).ok()?;
        canonical.ancestors().skip(1).find_map(|ancestor| {
            let is_app = ancestor
                .extension()
                .is_some_and(|extension| extension == "app");
            (is_app && ancestor.is_dir()).then(|| ancestor.to_path_buf())
        })
    }

    fn pinned_apple_team_signature_valid(path: &Path) -> bool {
        let Some(team) = pinned_apple_team_id() else {
            return false;
        };
        if !codesign_verifies_pinned_team(path, team) {
            return false;
        }
        match enclosing_app_bundle(path) {
            Some(bundle) => codesign_verifies_pinned_team(&bundle, team),
            None => true,
        }
    }

    fn is_locked_dir(dir: &Path) -> bool {
        fs::metadata(dir).is_ok_and(|meta| meta.is_dir() && meta.mode() & 0o022 == 0)
    }

    fn is_bundle_sibling(current_exe: &Path, path: &Path) -> bool {
        let (is_regular_nonsymlink, _uid, mode) = trusted_source::file_identity(path);
        if !is_regular_nonsymlink
            || mode & 0o022 != 0
            || path.file_name() != Some(OsStr::new("vanta-service"))
        {
            return false;
        }
        let (Ok(exe), Ok(helper)) = (fs::canonicalize(current_exe), fs::canonicalize(path)) else {
            return false;
        };
        let (Some(exe_dir), Some(helper_dir)) = (exe.parent(), helper.parent()) else {
            return false;
        };
        if exe_dir != helper_dir || exe_dir.file_name() != Some(OsStr::new("MacOS")) {
            return false;
        }
        let Some(contents_dir) = exe_dir.parent() else {
            return false;
        };
        let Some(bundle_dir) = contents_dir.parent() else {
            return false;
        };
        if contents_dir.file_name() != Some(OsStr::new("Contents"))
            || bundle_dir.extension() != Some(OsStr::new("app"))
            || !bundle_dir.is_dir()
        {
            return false;
        }
        for dir in [exe_dir, contents_dir, bundle_dir] {
            if !is_locked_dir(dir) {
                return false;
            }
        }
        true
    }

    fn service_source_trust(path: &Path) -> ServiceSourceTrust {
        let current_exe = std::env::current_exe().ok();
        service_source_trust_for(current_exe.as_deref(), path)
    }

    fn service_source_trust_for(current_exe: Option<&Path>, path: &Path) -> ServiceSourceTrust {
        let (is_regular_nonsymlink, uid, mode) = trusted_source::file_identity(path);
        let ancestors_ok =
            is_regular_nonsymlink && trusted_source::ancestors_root_owned_and_locked(path);
        let apple_ok = is_regular_nonsymlink && pinned_apple_team_signature_valid(path);
        let decision =
            decide_service_source_trust(is_regular_nonsymlink, uid, mode, ancestors_ok, apple_ok);
        if decision != ServiceSourceTrust::Untrusted {
            return decision;
        }
        if is_regular_nonsymlink && current_exe.is_some_and(|exe| is_bundle_sibling(exe, path)) {
            return ServiceSourceTrust::RunningBundle;
        }
        ServiceSourceTrust::Untrusted
    }

    /// Runtime debug escape hatch only; release builds always fail closed.
    fn debug_unsigned_source_allowed() -> bool {
        #[cfg(debug_assertions)]
        {
            std::env::var("VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE").as_deref() == Ok("1")
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }

    fn verify_service_source_trust(path: &Path, allow_unsigned_debug: bool) -> Result<(), String> {
        verify_service_source_trust_decision(service_source_trust(path), path, allow_unsigned_debug)
    }

    fn verify_service_source_trust_decision(
        decision: ServiceSourceTrust,
        path: &Path,
        allow_unsigned_debug: bool,
    ) -> Result<(), String> {
        if decision != ServiceSourceTrust::Untrusted {
            return Ok(());
        }
        if allow_unsigned_debug {
            eprintln!(
                "[vanta-service] WARNING: VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE=1 allows an untrusted debug service source: {}",
                path.display()
            );
            return Ok(());
        }
        Err(t!(
            "service.host.untrustedServiceSource",
            path = path.display()
        ))
    }

    /// Re-check the original signature on the root-owned copy when the source was
    /// accepted via the pinned Apple team rather than a root-locked path. This
    /// closes the swap window between initial codesign verification and hashing.
    /// Original signatures are preserved; we never re-sign the copy.
    fn pinned_signature_copy_guard() -> String {
        match pinned_apple_team_id() {
            Some(team) => format!(
                "/usr/bin/codesign --verify --strict {} '{INSTALL_BIN_PATH}' && ",
                shell_quote(&format!("-R={}", codesign_requirement(team)))
            ),
            None => String::new(),
        }
    }

    /// Shell snippet that terminates any core left behind by an earlier daemon.
    /// Gated on a matching process, then waits up to ~3s for a graceful exit
    /// before escalating to SIGKILL.
    fn orphan_core_cleanup_shell() -> String {
        format!(
            "(if /usr/bin/pgrep -f '^{INSTALLED_CORE_PATH}' >/dev/null 2>&1; then \
             /usr/bin/pkill -TERM -f '^{INSTALLED_CORE_PATH}' 2>/dev/null || true; \
             n=0; \
             while /usr/bin/pgrep -f '^{INSTALLED_CORE_PATH}' >/dev/null 2>&1 && [ \"$n\" -lt 30 ]; do \
               /bin/sleep 0.1; n=$((n+1)); \
             done; \
             if /usr/bin/pgrep -f '^{INSTALLED_CORE_PATH}' >/dev/null 2>&1; then \
               /usr/bin/pkill -KILL -f '^{INSTALLED_CORE_PATH}' 2>/dev/null || true; \
             fi; \
             fi)"
        )
    }

    pub fn install_service(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
    ) -> Result<(), String> {
        let src_bin = discover_or_build_service_binary()?;
        install_service_from_source(app_data_dir, trusted_binary_sha, &src_bin)
    }

    fn install_service_from_source(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
        src_bin: &Path,
    ) -> Result<(), String> {
        install_service_from_source_checked(
            app_data_dir,
            trusted_binary_sha,
            src_bin,
            debug_unsigned_source_allowed(),
        )
    }

    fn install_service_from_source_checked(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
        src_bin: &Path,
        allow_unsigned_debug: bool,
    ) -> Result<(), String> {
        // Trust gate runs before hashing, shell construction, or any authorization
        // prompt. An untrusted source must never reach osascript.
        let trust = service_source_trust(src_bin);
        verify_service_source_trust_decision(trust, src_bin, allow_unsigned_debug)?;
        let require_pinned_signature = trust == ServiceSourceTrust::PinnedAppleTeam;
        let (src_core, core_hash) =
            resolve_verified_service_core(app_data_dir, trusted_binary_sha)?;
        let bin_hash = crate::core::core_updater::sha256_file_hex(src_bin)?;
        let app_root = fs::canonicalize(app_data_dir)
            .map_err(|e| t!("service.host.resolveAppDataDirFailed", e = e))?;
        let policy_json = build_service_policy(&app_root)?;
        let plist_xml = build_plist_xml();

        let shell_cmd = install_service_shell(
            src_bin,
            &src_core,
            &bin_hash,
            &core_hash,
            &policy_json,
            &plist_xml,
            require_pinned_signature,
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

    /// Privileged install shell: copy both binaries, verify their hashes as root
    /// (TOCTOU guard; the trust root was checked before this script is built), and
    /// when trust came from the pinned Apple team, re-verify that signature on the
    /// root copy. Then install the policy/plist and start the launchd service.
    /// Original signatures are left untouched — never ad-hoc re-sign the copies.
    fn install_service_shell(
        src_bin: &Path,
        src_core: &Path,
        bin_hash: &str,
        core_hash: &str,
        policy_json: &str,
        plist_xml: &str,
        require_pinned_signature: bool,
    ) -> String {
        let src_q = shell_quote(&src_bin.to_string_lossy());
        let core_q = shell_quote(&src_core.to_string_lossy());
        let policy_q = shell_quote(policy_json);
        let plist_q = shell_quote(plist_xml);
        let bin_guard = shell_hash_guard(INSTALL_BIN_PATH, bin_hash, "vanta-service");
        let core_guard = shell_hash_guard(
            INSTALLED_CORE_PATH,
            core_hash,
            &t!("service.host.coreLabel"),
        );
        let core_cleanup = orphan_core_cleanup_shell();
        let signature_guard = if require_pinned_signature {
            pinned_signature_copy_guard()
        } else {
            String::new()
        };
        format!(
            "(launchctl bootout system/{SERVICE_LABEL} 2>/dev/null || true) && \
             {core_cleanup} && \
             rm -f '{INSTALL_BIN_PATH}' '{SOCKET_PATH}' '{POLICY_PATH}' && \
             mkdir -p '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             chown root:wheel '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             chmod 755 '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             cp {src_q} '{INSTALL_BIN_PATH}' && {bin_guard} && {signature_guard}\
             (xattr -c '{INSTALL_BIN_PATH}' 2>/dev/null || true) && \
             chown root:wheel '{INSTALL_BIN_PATH}' && \
             chmod 755 '{INSTALL_BIN_PATH}' && \
             cp {core_q} '{INSTALLED_CORE_PATH}' && {core_guard} && \
             (xattr -c '{INSTALLED_CORE_PATH}' 2>/dev/null || true) && \
             chown root:wheel '{INSTALLED_CORE_PATH}' && \
             chmod 755 '{INSTALLED_CORE_PATH}' && \
             printf '%s' {policy_q} > '{POLICY_PATH}' && \
             chown root:wheel '{POLICY_PATH}' && chmod 644 '{POLICY_PATH}' && \
             rm -f '{PLIST_PATH}' && \
             printf '%s' {plist_q} > '{PLIST_PATH}' && \
             chown root:wheel '{PLIST_PATH}' && \
             chmod 644 '{PLIST_PATH}' && \
             launchctl bootstrap system '{PLIST_PATH}'"
        )
    }

    /// Ask the daemon to refresh the root-owned config and geodata without
    /// restarting the core. The manager then PUTs the controller `/configs`
    /// endpoint with `super::root_runtime_path()` (inside the `-d` home).
    pub fn sync_root_runtime(config_path: &Path) -> Result<(), String> {
        let response = send_request(&serde_json::json!({
            "cmd": "reload",
            "configPath": config_path.to_string_lossy(),
        }))?;
        if response.ok {
            Ok(())
        } else {
            Err(response
                .error
                .unwrap_or_else(|| t!("service.host.syncRootRuntimeFailed")))
        }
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
        fn core_replace_outcome_maps_to_user_visible_result() {
            assert_eq!(map_core_replace_outcome(PrivilegedOutcome::Ran), Ok(()));
            assert_eq!(
                map_core_replace_outcome(PrivilegedOutcome::Cancelled),
                Err(t!("service.host.coreUpdateCancelled"))
            );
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
            // Bounded polling instead of a fixed sleep before SIGKILL.
            assert!(script.contains("while /usr/bin/pgrep"));
            assert!(script.contains("\"$n\" -lt 30"));
            assert!(script.contains("/bin/sleep 0.1"));
            assert!(!script.contains("sleep 1;"));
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
            // The previous core backup is mandatory, verified by hash, and never
            // best-effort.
            assert!(script.contains(&format!(
                "rm -f '{INSTALLED_CORE_PATH}.prev' && cp -p '{INSTALLED_CORE_PATH}' '{INSTALLED_CORE_PATH}.prev'"
            )));
            assert!(script.contains(&format!("[ -f '{INSTALLED_CORE_PATH}.prev' ]")));
            assert!(script.contains(&format!(
                "/usr/bin/shasum -a 256 '{INSTALLED_CORE_PATH}.prev'"
            )));
            assert!(!script.contains(&format!(
                "cp -p '{INSTALLED_CORE_PATH}' '{INSTALLED_CORE_PATH}.prev' 2>/dev/null || true"
            )));
            // Never strip the original signature with an ad-hoc re-sign.
            assert!(!script.contains("codesign"));
            // A core-only update must not bounce the launchd daemon.
            assert!(!script.contains("launchctl"));
            assert!(!script.contains(&format!("rm -f '{}'", INSTALLED_CORE_PATH)));
        }

        #[test]
        fn install_shell_keeps_root_copy_hash_guards_and_original_signatures() {
            let script = install_service_shell(
                Path::new("/tmp/staged-service"),
                Path::new("/tmp/staged-core"),
                "aaa111",
                "bbb222",
                "{\"ownerUid\":501}",
                "<plist/>",
                false,
            );
            assert!(script.contains("/tmp/staged-service"));
            assert!(script.contains("/tmp/staged-core"));
            assert!(script.contains("= 'aaa111'"));
            assert!(script.contains("= 'bbb222'"));
            assert!(script.contains("launchctl bootstrap system"));
            assert!(!script.contains("codesign --force"));
            assert!(!script.contains("--sign -"));
        }

        #[test]
        fn generated_privileged_scripts_parse_as_shell() {
            let scripts = [
                replace_installed_core_shell(Path::new("/tmp/staged core"), "abc123"),
                rollback_installed_core_shell(Path::new("/tmp/prev core"), "abc123"),
                install_service_shell(
                    Path::new("/tmp/staged-service"),
                    Path::new("/tmp/staged-core"),
                    "aaa111",
                    "bbb222",
                    r#"{"ownerUid":501}"#,
                    "<plist/>",
                    false,
                ),
                orphan_core_cleanup_shell(),
            ];
            for script in scripts {
                let status = Command::new("/bin/sh")
                    .arg("-n")
                    .arg("-c")
                    .arg(&script)
                    .status()
                    .unwrap();
                assert!(status.success(), "invalid shell syntax: {script}");
            }
        }

        #[test]
        fn rollback_shell_restores_verifies_and_refuses_silent_success() {
            let script = rollback_installed_core_shell(Path::new("/tmp/prev-core"), "deadbeef");
            assert!(script.contains("mv -f '/tmp/prev-core'"));
            assert!(script.contains("chown root:wheel"));
            assert!(script.contains("chmod 755"));
            assert!(script.contains("'deadbeef'"));
            assert!(script.contains("/usr/bin/shasum -a 256"));
            assert!(script.contains("exit 1"));

            // A missing .prev now fails before building/running any shell.
            let missing = PathBuf::from(format!("{INSTALLED_CORE_PATH}.prev.missing-test"));
            assert!(rollback_core_hash(&missing).is_err());
        }

        #[test]
        fn pinned_team_requirement_is_quoted_and_validated() {
            assert_eq!(validated_pinned_team("  ABCDE12345 "), Some("ABCDE12345"));
            assert_eq!(validated_pinned_team(""), None);
            assert_eq!(validated_pinned_team("BAD\" or true"), None);
            assert_eq!(
                codesign_requirement("ABCDE12345"),
                "anchor apple generic and certificate leaf[subject.OU] = \"ABCDE12345\""
            );
            if let Some(team) = pinned_apple_team_id() {
                assert!(team.bytes().all(|byte| byte.is_ascii_alphanumeric()));
            }
        }

        #[test]
        fn user_owned_mode_0755_helper_is_untrusted_unless_debug_opt_in() {
            use std::os::unix::fs::PermissionsExt;
            let dir = temp_dir("trust-decision");
            let helper = dir.join("vanta-service");
            fs::write(&helper, b"#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();

            assert_eq!(service_source_trust(&helper), ServiceSourceTrust::Untrusted);
            assert!(verify_service_source_trust(&helper, false).is_err());
            // Only an explicit (debug-only) opt-in may override the decision.
            assert!(verify_service_source_trust(&helper, true).is_ok());
            let _ = fs::remove_dir_all(&dir);
        }

        fn bundle_fixture(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
            use std::os::unix::fs::PermissionsExt;
            let dir = temp_dir(tag);
            let bundle = dir.join("Vanta.app");
            let macos = bundle.join("Contents/MacOS");
            fs::create_dir_all(&macos).unwrap();
            for d in [&bundle, &bundle.join("Contents"), &macos] {
                fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
            }
            let exe = macos.join("vanta");
            let helper = macos.join("vanta-service");
            for file in [&exe, &helper] {
                fs::write(file, b"binary").unwrap();
                fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
            }
            (dir, exe, helper)
        }

        #[test]
        fn running_bundle_sibling_is_trusted() {
            let (dir, exe, helper) = bundle_fixture("bundle-sibling-ok");
            assert_eq!(
                service_source_trust_for(Some(&exe), &helper),
                ServiceSourceTrust::RunningBundle
            );
            assert!(verify_service_source_trust_decision(
                ServiceSourceTrust::RunningBundle,
                &helper,
                false
            )
            .is_ok());
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn running_bundle_sibling_rejects_untrusted_sources() {
            use std::os::unix::fs::PermissionsExt;
            let (dir, exe, helper) = bundle_fixture("bundle-sibling-bad");
            let bundle = dir.join("Vanta.app");
            let contents = bundle.join("Contents");
            let macos = contents.join("MacOS");
            let set_mode = |path: &Path, mode: u32| {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            };
            let assert_untrusted = |exe: Option<&Path>, helper: &Path| {
                assert_eq!(
                    service_source_trust_for(exe, helper),
                    ServiceSourceTrust::Untrusted,
                    "expected untrusted: {}",
                    helper.display()
                );
            };

            for target in [&helper, &macos, &contents, &bundle] {
                set_mode(target, 0o775);
                assert_untrusted(Some(&exe), &helper);
                set_mode(target, 0o755);
            }

            let outside = dir.join("vanta-service");
            fs::write(&outside, b"binary").unwrap();
            set_mode(&outside, 0o755);
            assert_untrusted(Some(&exe), &outside);
            assert_untrusted(Some(&exe), &macos.join("../../../vanta-service"));
            assert_untrusted(None, &helper);

            let renamed = macos.join("vanta-service2");
            fs::copy(&helper, &renamed).unwrap();
            set_mode(&renamed, 0o755);
            assert_untrusted(Some(&exe), &renamed);

            let dev_dir = dir.join("target/debug");
            fs::create_dir_all(&dev_dir).unwrap();
            let dev_exe = dev_dir.join("vanta");
            let dev_helper = dev_dir.join("vanta-service");
            for file in [&dev_exe, &dev_helper] {
                fs::write(file, b"binary").unwrap();
                set_mode(file, 0o755);
            }
            assert_untrusted(Some(&dev_exe), &dev_helper);

            let real = dir.join("real-vanta-service");
            fs::rename(&helper, &real).unwrap();
            std::os::unix::fs::symlink(&real, &helper).unwrap();
            assert_untrusted(Some(&exe), &helper);

            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn rejects_replaced_user_owned_helper_before_any_privileged_command() {
            use std::os::unix::fs::PermissionsExt;
            let dir = temp_dir("untrusted-source");
            let helper = dir.join("vanta-service");
            fs::write(&helper, b"#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();

            let before = PRIVILEGED_SHELL_CALLS.load(std::sync::atomic::Ordering::SeqCst);
            let err = install_service_from_source_checked(&dir, None, &helper, false)
                .expect_err("a user-owned 0755 helper must be rejected");
            assert_eq!(
                err,
                t!(
                    "service.host.untrustedServiceSource",
                    path = helper.display()
                )
            );
            assert_eq!(
                PRIVILEGED_SHELL_CALLS.load(std::sync::atomic::Ordering::SeqCst),
                before,
                "no privileged command may be built/run for an untrusted source"
            );
            let _ = fs::remove_dir_all(&dir);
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
    #[cfg(target_os = "linux")]
    {
        linux::is_service_installed()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

pub fn probe() -> (bool, bool, Option<String>) {
    #[cfg(target_os = "macos")]
    {
        macos::probe()
    }
    #[cfg(target_os = "linux")]
    {
        linux::probe()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    #[cfg(target_os = "linux")]
    {
        linux::service_start_mihomo(bin_path, config_dir, config_path, log_retention_days)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    #[cfg(target_os = "linux")]
    {
        linux::service_stop_mihomo()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Ok(())
    }
}

/// Ask the privileged daemon to refresh the root-owned runtime config and
/// geodata without restarting Mihomo. After this succeeds the manager PUTs the
/// controller `/configs` endpoint with `root_runtime_path()`.
pub fn sync_root_runtime(config_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::sync_root_runtime(config_path)
    }
    #[cfg(target_os = "linux")]
    {
        linux::sync_root_runtime(config_path)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = config_path;
        Err(t!("service.host.serviceModeNotImplemented"))
    }
}

pub fn replace_installed_core(src_core: &Path, expected_sha: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::replace_installed_core(src_core, expected_sha)
    }
    #[cfg(target_os = "linux")]
    {
        linux::replace_installed_core(src_core, expected_sha)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    #[cfg(target_os = "linux")]
    {
        linux::rollback_installed_core()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    #[cfg(target_os = "linux")]
    {
        linux::install_service(app_data_dir, trusted_binary_sha)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    #[cfg(target_os = "linux")]
    {
        linux::uninstall_service()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Err(t!("service.host.serviceModeUninstallUnsupported"))
    }
}

#[cfg(any(target_os = "linux", test))]
mod linux_helpers {
    use crate::t;
    use std::path::Path;

    pub const INSTALL_DIR: &str = "/var/lib/vanta";
    pub const INSTALLED_CORE_DIR: &str = "/var/lib/vanta/bin";
    pub const INSTALLED_CORE_PATH: &str = "/var/lib/vanta/bin/mihomo";
    pub const INSTALL_BIN_PATH: &str = "/var/lib/vanta/vanta-service";
    pub const SOCKET_PATH: &str = "/var/lib/vanta/service.sock";
    pub const POLICY_PATH: &str = "/var/lib/vanta/service-policy.json";
    pub const UNIT_NAME: &str = "vanta-service.service";
    pub const UNIT_PATH: &str = "/etc/systemd/system/vanta-service.service";

    pub fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    fn is_executable_file(path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(path)
                .map(|meta| meta.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            true
        }
    }

    fn command_in_path(name: &str, path_var: Option<&std::ffi::OsStr>) -> bool {
        let Some(path_var) = path_var else {
            return false;
        };
        std::env::split_paths(path_var).any(|dir| is_executable_file(&dir.join(name)))
    }

    /// Runtime capability probe for Linux TUN service mode: kernel TUN device,
    /// booted systemd, and the privileged/system service tooling must exist.
    pub fn tun_environment_ready(
        tun_device: &Path,
        systemd_marker: &Path,
        path_var: Option<&std::ffi::OsStr>,
    ) -> bool {
        tun_device.exists()
            && systemd_marker.exists()
            && command_in_path("systemctl", path_var)
            && command_in_path("pkexec", path_var)
    }

    pub fn hash_guard(dest: &str, expected: &str, label: &str) -> String {
        let failure = shell_quote(&t!("service.daemon.integrityCheckFailed", label = label));
        format!(
            "{{ [ \"$(sha256sum '{dest}' | awk '{{print $1}}')\" = '{expected}' ] || \
             {{ rm -f '{dest}'; echo {failure} >&2; exit 1; }}; }}"
        )
    }

    /// Hash check without deleting the target (used when verifying a rollback).
    pub fn hash_check(dest: &str, expected: &str, label: &str) -> String {
        let failure = shell_quote(&t!("service.daemon.integrityCheckFailed", label = label));
        format!(
            "{{ [ \"$(sha256sum '{dest}' | awk '{{print $1}}')\" = '{expected}' ] || \
             {{ echo {failure} >&2; exit 1; }}; }}"
        )
    }

    pub fn render_systemd_unit(service_bin: &str) -> String {
        format!(
            "[Unit]\n\
Description=Vanta Privileged Mihomo Service\n\
After=network.target\n\
\n\
[Service]\n\
Type=simple\n\
ExecStart={service_bin}\n\
Restart=on-failure\n\
RestartSec=2\n\
\n\
[Install]\n\
WantedBy=multi-user.target\n"
        )
    }

    pub fn build_linux_install_script(
        src_bin: &Path,
        bin_hash: &str,
        src_core: &Path,
        core_hash: &str,
        policy_json: &str,
    ) -> String {
        let src_q = shell_quote(&src_bin.to_string_lossy());
        let core_q = shell_quote(&src_core.to_string_lossy());
        let policy_q = shell_quote(policy_json);
        let unit_q = shell_quote(&render_systemd_unit(INSTALL_BIN_PATH));
        let bin_guard = hash_guard(INSTALL_BIN_PATH, bin_hash, "vanta-service");
        let core_guard = hash_guard(
            INSTALLED_CORE_PATH,
            core_hash,
            &t!("service.host.coreLabel"),
        );
        format!(
            "(systemctl stop {UNIT_NAME} 2>/dev/null || true) && \
             install -d -m 0755 -o root -g root '{INSTALL_DIR}' '{INSTALLED_CORE_DIR}' && \
             rm -f '{INSTALL_BIN_PATH}' '{SOCKET_PATH}' '{POLICY_PATH}' && \
             install -m 0755 -o root -g root {src_q} '{INSTALL_BIN_PATH}' && {bin_guard} && \
             install -m 0755 -o root -g root {core_q} '{INSTALLED_CORE_PATH}' && {core_guard} && \
             printf '%s' {policy_q} > '{POLICY_PATH}' && \
             chown root:root '{POLICY_PATH}' && chmod 644 '{POLICY_PATH}' && \
             printf '%s' {unit_q} > '{UNIT_PATH}' && \
             chown root:root '{UNIT_PATH}' && chmod 644 '{UNIT_PATH}' && \
             systemctl daemon-reload && \
             systemctl enable --now {UNIT_NAME}"
        )
    }

    pub fn build_linux_uninstall_script() -> String {
        format!(
            "(systemctl disable --now {UNIT_NAME} 2>/dev/null || true) && \
             rm -f '{UNIT_PATH}' && \
             systemctl daemon-reload && \
             rm -rf '{INSTALL_DIR}'"
        )
    }

    pub fn build_linux_replace_core_script(src_core: &Path, expected_sha: &str) -> String {
        let src_q = shell_quote(&src_core.to_string_lossy());
        let tmp = format!("{INSTALLED_CORE_PATH}.new");
        let tmp_q = shell_quote(&tmp);
        let core_q = shell_quote(INSTALLED_CORE_PATH);
        let prev_q = shell_quote(&format!("{INSTALLED_CORE_PATH}.prev"));
        let core_guard = hash_guard(&tmp, expected_sha, &t!("service.host.coreLabel"));
        let backup_failure = shell_quote(&t!("service.host.coreBackupFailed"));
        format!(
            "install -d -m 0755 -o root -g root '{INSTALLED_CORE_DIR}' && \
             rm -f {tmp_q} && cp {src_q} {tmp_q} && {core_guard} && \
             chown root:root {tmp_q} && chmod 755 {tmp_q} && \
             if [ -f {core_q} ]; then \
               rm -f {prev_q} && cp -p {core_q} {prev_q} && [ -f {prev_q} ] && \
               [ \"$(sha256sum {core_q} | awk '{{print $1}}')\" = \
                 \"$(sha256sum {prev_q} | awk '{{print $1}}')\" ] \
               || {{ echo {backup_failure} >&2; exit 1; }}; \
             else rm -f {prev_q}; fi && \
             mv -f {tmp_q} {core_q}"
        )
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn build_linux_rollback_core_script(expected_sha: &str) -> String {
        let prev_q = shell_quote(&format!("{INSTALLED_CORE_PATH}.prev"));
        let core_q = shell_quote(INSTALLED_CORE_PATH);
        let verify = hash_check(
            INSTALLED_CORE_PATH,
            expected_sha,
            &t!("service.host.coreLabel"),
        );
        format!(
            "mv -f {prev_q} {core_q} && \
             chown root:root {core_q} && \
             chmod 755 {core_q} && {verify}"
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::fs;

        #[test]
        fn runtime_probe_requires_tun_systemd_and_privileged_tools() {
            let dir = std::env::temp_dir().join(format!(
                "vanta-service-probe-{}",
                uuid::Uuid::new_v4().simple()
            ));
            let bin_dir = dir.join("bin");
            fs::create_dir_all(&bin_dir).unwrap();
            let tun = dir.join("tun");
            let systemd = dir.join("systemd");
            fs::write(&tun, b"").unwrap();
            fs::write(&systemd, b"").unwrap();
            for tool in ["systemctl", "pkexec"] {
                let path = bin_dir.join(tool);
                fs::write(&path, b"#!/bin/sh\n").unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
                }
            }
            let path_var = std::ffi::OsString::from(bin_dir.as_os_str());
            assert!(tun_environment_ready(&tun, &systemd, Some(&path_var)));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(bin_dir.join("pkexec"), fs::Permissions::from_mode(0o644))
                    .unwrap();
                assert!(!tun_environment_ready(&tun, &systemd, Some(&path_var)));
            }
            assert!(!tun_environment_ready(
                &dir.join("missing-tun"),
                &systemd,
                Some(&path_var)
            ));
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn renders_systemd_unit_with_restart_policy() {
            let unit = render_systemd_unit(INSTALL_BIN_PATH);
            assert!(unit.contains("[Unit]"));
            assert!(unit.contains("[Service]"));
            assert!(unit.contains(&format!("ExecStart={INSTALL_BIN_PATH}")));
            assert!(unit.contains("Restart=on-failure"));
            assert!(unit.contains("WantedBy=multi-user.target"));
        }

        #[test]
        fn linux_install_script_verifies_hashes_and_uses_root_ownership() {
            let script = build_linux_install_script(
                Path::new("/tmp/it's vanta-service"),
                "aaa111",
                Path::new("/tmp/mihomo"),
                "bbb222",
                r#"{"ownerUid":1000}"#,
            );
            assert!(script.contains("'/tmp/it'\\''s vanta-service'"));
            assert!(script.contains("sha256sum"));
            assert!(script.contains("aaa111"));
            assert!(script.contains("bbb222"));
            assert!(script.contains("-o root -g root"));
            assert!(script.contains("systemctl enable --now vanta-service.service"));
            assert!(!script.contains("setcap"));
        }

        #[test]
        fn linux_replace_and_uninstall_scripts_are_atomic_and_clean() {
            let replace = build_linux_replace_core_script(Path::new("/tmp/new-mihomo"), "ccc333");
            assert!(replace.contains(&format!("{INSTALLED_CORE_PATH}.new")));
            assert!(replace.contains(&format!("{INSTALLED_CORE_PATH}.prev")));
            assert!(replace.contains("ccc333"));
            assert!(replace.contains(&format!(
                "mv -f '{INSTALLED_CORE_PATH}.new' '{INSTALLED_CORE_PATH}'"
            )));
            assert!(!replace.contains("systemctl"));
            assert!(!replace.contains("2>/dev/null || true"));
            assert!(replace.contains(&format!(
                "rm -f '{INSTALLED_CORE_PATH}.prev' && cp -p '{INSTALLED_CORE_PATH}' '{INSTALLED_CORE_PATH}.prev'"
            )));
            assert!(replace.contains(&format!("[ -f '{INSTALLED_CORE_PATH}.prev' ]")));
            assert!(replace.contains(&format!("sha256sum '{INSTALLED_CORE_PATH}.prev'")));

            let uninstall = build_linux_uninstall_script();
            assert!(uninstall.contains("systemctl disable --now vanta-service.service"));
            assert!(uninstall.contains(&format!("rm -f '{UNIT_PATH}'")));
            assert!(uninstall.contains(&format!("rm -rf '{INSTALL_DIR}'")));

            let rollback = build_linux_rollback_core_script("ddd444");
            assert!(rollback.contains(&format!(
                "mv -f '{INSTALLED_CORE_PATH}.prev' '{INSTALLED_CORE_PATH}'"
            )));
            assert!(rollback.contains("chown root:root"));
            assert!(rollback.contains("chmod 755"));
            assert!(rollback.contains("'ddd444'"));
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::linux_helpers::{
        build_linux_install_script, build_linux_replace_core_script,
        build_linux_rollback_core_script, build_linux_uninstall_script, INSTALLED_CORE_DIR,
        INSTALLED_CORE_PATH, INSTALL_BIN_PATH, POLICY_PATH, SOCKET_PATH, UNIT_PATH,
    };
    use super::trusted_core::{
        ensure_not_group_world_writable, resolve_verified_service_core, rollback_core_hash,
    };
    use super::trusted_source;
    use super::{decide_service_source_trust, ServiceResponse, ServiceSourceTrust};
    use crate::t;
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    pub fn probe_tun_support() -> bool {
        super::linux_helpers::tun_environment_ready(
            Path::new("/dev/net/tun"),
            Path::new("/run/systemd/system"),
            std::env::var_os("PATH").as_deref(),
        )
    }

    pub fn is_service_installed() -> bool {
        Path::new(UNIT_PATH).is_file()
            && Path::new(INSTALL_BIN_PATH).is_file()
            && Path::new(POLICY_PATH).is_file()
    }

    pub fn send_request(payload: &serde_json::Value) -> Result<ServiceResponse, String> {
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
        BufReader::new(&stream)
            .read_line(&mut line)
            .map_err(|e| t!("service.host.readServiceResponseFailed", e = e))?;
        serde_json::from_str::<ServiceResponse>(line.trim())
            .map_err(|e| t!("service.host.parseServiceResponseFailed", e = e))
    }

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

    fn run_pkexec_shell(script: &str) -> Result<(), String> {
        let output = Command::new("pkexec")
            .args(["/bin/sh", "-c", script])
            .output()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    t!("service.host.pkexecMissing")
                } else {
                    t!("service.host.linuxAuthPromptFailed", e = e)
                }
            })?;
        if output.status.success() {
            return Ok(());
        }
        // polkit exits 126 when the user dismisses/cancels authentication.
        if output.status.code() == Some(126) {
            return Err(t!("service.host.adminAuthorizationCancelled"));
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            t!("service.host.adminAuthorizationFailed")
        } else {
            stderr
        })
    }

    fn discover_service_binary() -> Result<PathBuf, String> {
        let allow_unsigned_debug = debug_unsigned_source_allowed();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let sibling = dir.join("vanta-service");
                if sibling.is_file() {
                    // Verify trust before the helper is hashed or promoted to root.
                    verify_service_source_trust(&sibling, allow_unsigned_debug)?;
                    return Ok(sibling);
                }
            }
        }
        #[cfg(debug_assertions)]
        {
            let fallback =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/vanta-service");
            if fallback.is_file() {
                verify_service_source_trust(&fallback, allow_unsigned_debug)?;
                return Ok(fallback);
            }
        }
        Err(t!("service.host.vantaServiceBinaryMissing"))
    }

    fn service_source_trust(path: &Path) -> ServiceSourceTrust {
        let (is_regular_nonsymlink, uid, mode) = trusted_source::file_identity(path);
        let ancestors_ok =
            is_regular_nonsymlink && trusted_source::ancestors_root_owned_and_locked(path);
        decide_service_source_trust(is_regular_nonsymlink, uid, mode, ancestors_ok, false)
    }

    /// Runtime debug escape hatch only; release builds always fail closed.
    fn debug_unsigned_source_allowed() -> bool {
        #[cfg(debug_assertions)]
        {
            std::env::var("VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE").as_deref() == Ok("1")
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }

    fn verify_service_source_trust(path: &Path, allow_unsigned_debug: bool) -> Result<(), String> {
        if service_source_trust(path) != ServiceSourceTrust::Untrusted {
            return Ok(());
        }
        if allow_unsigned_debug {
            eprintln!(
                "[vanta-service] WARNING: VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE=1 allows an untrusted debug service source: {}",
                path.display()
            );
            return Ok(());
        }
        Err(t!(
            "service.host.untrustedServiceSource",
            path = path.display()
        ))
    }

    pub fn replace_installed_core(src_core: &Path, expected_sha: &str) -> Result<(), String> {
        ensure_not_group_world_writable(src_core)?;
        let script = build_linux_replace_core_script(src_core, expected_sha);
        run_pkexec_shell(&script)
    }

    pub fn rollback_installed_core() -> Result<(), String> {
        let prev = format!("{INSTALLED_CORE_PATH}.prev");
        let prev_hash = rollback_core_hash(Path::new(&prev))?;
        run_pkexec_shell(&build_linux_rollback_core_script(&prev_hash))
    }

    pub fn install_service(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
    ) -> Result<(), String> {
        let src_bin = discover_service_binary()?;
        install_service_from_source(app_data_dir, trusted_binary_sha, &src_bin)
    }

    fn install_service_from_source(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
        src_bin: &Path,
    ) -> Result<(), String> {
        install_service_from_source_checked(
            app_data_dir,
            trusted_binary_sha,
            src_bin,
            debug_unsigned_source_allowed(),
        )
    }

    fn install_service_from_source_checked(
        app_data_dir: &Path,
        trusted_binary_sha: Option<&str>,
        src_bin: &Path,
        allow_unsigned_debug: bool,
    ) -> Result<(), String> {
        // Trust gate runs before hashing, shell construction, or pkexec.
        verify_service_source_trust(src_bin, allow_unsigned_debug)?;
        let (src_core, core_hash) =
            resolve_verified_service_core(app_data_dir, trusted_binary_sha)?;
        let bin_hash = crate::core::core_updater::sha256_file_hex(src_bin)?;
        let app_root = fs::canonicalize(app_data_dir)
            .map_err(|e| t!("service.host.resolveAppDataDirFailed", e = e))?;
        let owner_uid = unsafe { libc::geteuid() };
        let policy_json = serde_json::to_string(&serde_json::json!({
            "ownerUid": owner_uid,
            "allowedBinRoots": [INSTALLED_CORE_DIR],
            "enforceRootOwner": true,
            "configDir": app_root.to_string_lossy(),
            "configPath": app_root.join("runtime.yaml").to_string_lossy(),
        }))
        .map_err(|e| t!("service.host.serializeServicePolicyFailed", e = e))?;

        let script =
            build_linux_install_script(src_bin, &bin_hash, &src_core, &core_hash, &policy_json);
        run_pkexec_shell(&script)?;

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if send_request(&serde_json::json!({ "cmd": "ping" }))
                .map(|r| r.ok)
                .unwrap_or(false)
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Err(t!(
            "service.host.serviceNotResponding",
            LOG_PATH = "journalctl -u vanta-service"
        ))
    }

    /// Ask the daemon to refresh the root-owned config and geodata without
    /// restarting the core. The manager then PUTs the controller `/configs`
    /// endpoint with `super::root_runtime_path()` (inside the `-d` home).
    pub fn sync_root_runtime(config_path: &Path) -> Result<(), String> {
        let response = send_request(&serde_json::json!({
            "cmd": "reload",
            "configPath": config_path.to_string_lossy(),
        }))?;
        if response.ok {
            Ok(())
        } else {
            Err(response
                .error
                .unwrap_or_else(|| t!("service.host.syncRootRuntimeFailed")))
        }
    }

    pub fn uninstall_service() -> Result<(), String> {
        run_pkexec_shell(&build_linux_uninstall_script())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        #[test]
        fn rejects_user_owned_helper_source_as_untrusted() {
            let dir = std::env::temp_dir().join(format!(
                "vanta-linux-service-trust-{}",
                uuid::Uuid::new_v4().simple()
            ));
            fs::create_dir_all(&dir).unwrap();
            let helper = dir.join("vanta-service");
            fs::write(&helper, b"#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();

            assert_eq!(service_source_trust(&helper), ServiceSourceTrust::Untrusted);
            let err = verify_service_source_trust(&helper, false).unwrap_err();
            assert_eq!(
                err,
                t!(
                    "service.host.untrustedServiceSource",
                    path = helper.display()
                )
            );
            // Only the explicit debug opt-in lets the caller proceed.
            assert!(verify_service_source_trust(&helper, true).is_ok());
            let _ = fs::remove_dir_all(&dir);
        }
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
        assert!(!protocol_compatible(true, Some("0.5.3")));
        assert!(!protocol_compatible(true, None));
        assert!(!protocol_compatible(false, Some(SERVICE_PROTOCOL_VERSION)));
    }
}

#[cfg(test)]
mod service_source_trust_tests {
    use super::{
        decide_service_source_trust, root_runtime_path, ServiceSourceTrust, SERVICE_ROOT_DATA_DIR,
    };
    use std::path::Path;

    #[test]
    fn trust_decision_requires_root_owned_or_pinned_apple_team() {
        // Root-owned, non-writable file with locked ancestors -> trusted.
        assert_eq!(
            decide_service_source_trust(true, 0, 0o755, true, false),
            ServiceSourceTrust::RootOwned
        );
        // Counterexample: a replaced helper owned by a regular user, mode 0755.
        assert_eq!(
            decide_service_source_trust(true, 501, 0o755, true, false),
            ServiceSourceTrust::Untrusted
        );
        // Root-owned but group/world writable, or with a writable ancestor.
        assert_eq!(
            decide_service_source_trust(true, 0, 0o775, true, false),
            ServiceSourceTrust::Untrusted
        );
        assert_eq!(
            decide_service_source_trust(true, 0, 0o755, false, false),
            ServiceSourceTrust::Untrusted
        );
        // Symlinks are never accepted, even if every other fact looks good.
        assert_eq!(
            decide_service_source_trust(false, 0, 0o755, true, true),
            ServiceSourceTrust::Untrusted
        );
        // A verified Apple-team signature is the alternative for user-writable
        // bundle locations (e.g. /Applications is group-writable on macOS).
        assert_eq!(
            decide_service_source_trust(true, 501, 0o755, false, true),
            ServiceSourceTrust::PinnedAppleTeam
        );
    }

    #[test]
    fn root_runtime_path_lives_inside_the_root_data_dir() {
        let path = root_runtime_path();
        assert_eq!(
            path.parent(),
            Some(Path::new(SERVICE_ROOT_DATA_DIR)),
            "root runtime config must be inside mihomo's -d home"
        );
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("runtime.yaml")
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            path,
            std::path::PathBuf::from("/Library/Application Support/Vanta/data/runtime.yaml")
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            path,
            std::path::PathBuf::from("/var/lib/vanta/data/runtime.yaml")
        );
    }
}
