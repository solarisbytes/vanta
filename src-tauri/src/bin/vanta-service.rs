//! Lightweight privileged helper daemon for Vanta Mihomo TUN mode on macOS.
//! Listens on a local Unix domain socket and manages a single Mihomo child process.
//!
//! Security model:
//! - The socket lives in the root-owned install directory and is chowned to the
//!   installing user with mode 0600. The daemon also verifies the peer UID via
//!   `getpeereid`/`SO_PEERCRED` before handling any request.
//! - Start requests are validated against a root-owned policy file written at
//!   install time: only allowlisted binary roots and the exact app config paths
//!   are accepted, and all paths are canonicalized to defeat symlink escapes.
//! - The Mihomo binary must be root-owned and not group/world writable, so the
//!   service never executes binaries from user-writable directories.
//! - PID and log files live in the root-owned install directory rather than
//!   world-writable `/tmp`, preventing symlink/hijack attacks.

#[cfg(unix)]
mod unix_daemon {
    use serde::{Deserialize, Serialize};
    use std::ffi::CString;
    use std::fs;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use vanta_lib::logging::{LogPolicy, RotatingFile, DEFAULT_LOG_RETENTION_DAYS};
    use vanta_lib::t;
    use vanta_lib::GEODATA_FILES;

    #[cfg(target_os = "macos")]
    const INSTALL_DIR: &str = "/Library/Application Support/Vanta";
    #[cfg(target_os = "macos")]
    const INSTALLED_CORE_PATH: &str = "/Library/Application Support/Vanta/bin/mihomo";
    #[cfg(target_os = "macos")]
    const SOCKET_PATH: &str = "/Library/Application Support/Vanta/service.sock";
    #[cfg(target_os = "macos")]
    const PID_PATH: &str = "/Library/Application Support/Vanta/mihomo.pid";
    #[cfg(target_os = "macos")]
    const LOG_PATH: &str = "/Library/Application Support/Vanta/mihomo.log";
    #[cfg(target_os = "macos")]
    const ROOT_CONFIG_PATH: &str = "/Library/Application Support/Vanta/data/runtime.yaml";
    #[cfg(target_os = "macos")]
    const ROOT_DATA_DIR: &str = "/Library/Application Support/Vanta/data";
    #[cfg(target_os = "macos")]
    const POLICY_PATH: &str = "/Library/Application Support/Vanta/service-policy.json";

    #[cfg(target_os = "linux")]
    const INSTALL_DIR: &str = "/var/lib/vanta";
    #[cfg(target_os = "linux")]
    const INSTALLED_CORE_PATH: &str = "/var/lib/vanta/bin/mihomo";
    #[cfg(target_os = "linux")]
    const SOCKET_PATH: &str = "/var/lib/vanta/service.sock";
    #[cfg(target_os = "linux")]
    const PID_PATH: &str = "/var/lib/vanta/mihomo.pid";
    #[cfg(target_os = "linux")]
    const LOG_PATH: &str = "/var/lib/vanta/mihomo.log";
    #[cfg(target_os = "linux")]
    const ROOT_CONFIG_PATH: &str = "/var/lib/vanta/data/runtime.yaml";
    #[cfg(target_os = "linux")]
    const ROOT_DATA_DIR: &str = "/var/lib/vanta/data";
    #[cfg(target_os = "linux")]
    const POLICY_PATH: &str = "/var/lib/vanta/service-policy.json";

    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const INSTALL_DIR: &str = "/var/lib/vanta";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const INSTALLED_CORE_PATH: &str = "/var/lib/vanta/bin/mihomo";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const SOCKET_PATH: &str = "/var/lib/vanta/service.sock";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const PID_PATH: &str = "/var/lib/vanta/mihomo.pid";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const LOG_PATH: &str = "/var/lib/vanta/mihomo.log";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const ROOT_CONFIG_PATH: &str = "/var/lib/vanta/data/runtime.yaml";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const ROOT_DATA_DIR: &str = "/var/lib/vanta/data";
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    const POLICY_PATH: &str = "/var/lib/vanta/service-policy.json";
    const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;
    const MAX_GEODATA_BYTES: u64 = 128 * 1024 * 1024;
    const MAX_CONCURRENT_CONNECTIONS: usize = 8;
    const CONNECTION_QUEUE: usize = 32;
    const SERVICE_VERSION: &str = "0.5.4";
    const STARTUP_READINESS_WINDOW: Duration = Duration::from_millis(1500);
    const STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(25);

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ServicePolicy {
        owner_uid: u32,
        allowed_bin_roots: Vec<String>,
        #[serde(default = "default_true")]
        enforce_root_owner: bool,
        config_dir: String,
        config_path: String,
    }

    fn default_true() -> bool {
        true
    }

    #[derive(Debug, Deserialize)]
    #[serde(tag = "cmd", rename_all = "camelCase")]
    enum Request {
        Ping,
        Status,
        Stop,
        Reload {
            #[serde(rename = "configPath")]
            config_path: String,
        },
        Start {
            #[serde(rename = "binPath")]
            bin_path: String,
            #[serde(rename = "configDir")]
            config_dir: String,
            #[serde(rename = "configPath")]
            config_path: String,
            #[serde(rename = "logRetentionDays", default)]
            log_retention_days: Option<u32>,
        },
    }

    #[derive(Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Response {
        ok: bool,
        running: bool,
        pid: Option<u32>,
        version: String,
        error: Option<String>,
    }

    impl Response {
        fn success(running: bool, pid: Option<u32>) -> Self {
            Self {
                ok: true,
                running,
                pid,
                version: SERVICE_VERSION.to_string(),
                error: None,
            }
        }

        fn failure(message: impl Into<String>) -> Self {
            Self {
                ok: false,
                running: false,
                pid: None,
                version: SERVICE_VERSION.to_string(),
                error: Some(message.into()),
            }
        }
    }

    struct ManagedCore {
        child: Option<Child>,
        log_threads: Vec<JoinHandle<()>>,
    }

    impl ManagedCore {
        fn new() -> Self {
            Self {
                child: None,
                log_threads: Vec::new(),
            }
        }

        fn is_running(&mut self) -> (bool, Option<u32>) {
            if let Some(child) = self.child.as_mut() {
                match child.try_wait() {
                    Ok(None) => return (true, Some(child.id())),
                    _ => {
                        self.child = None;
                        let _ = fs::remove_file(PID_PATH);
                    }
                }
            }
            (false, None)
        }

        fn stop(&mut self) {
            if let Some(mut child) = self.child.take() {
                // SIGTERM first so Mihomo tears down its TUN device, restores
                // routes/DNS and closes connections. SIGKILL skips that cleanup
                // and can leave the host resolver/routing table broken.
                signal_pid(child.id(), "-TERM");
                if !wait_for_exit(&mut child, Duration::from_secs(3)) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            for handle in self.log_threads.drain(..) {
                let _ = handle.join();
            }
            cleanup_stale_pid();
        }

        fn start(
            &mut self,
            bin: &Path,
            config_dir: &Path,
            config_path: &Path,
            log_policy: LogPolicy,
            owner_uid: u32,
        ) -> Result<u32, String> {
            self.stop();
            // Kill a core left behind by a previous daemon instance that was
            // replaced without graceful shutdown (it would still hold the
            // controller/proxy ports and make our child exit on bind errors).
            kill_orphan_cores();

            let log_sink = match RotatingFile::with_owner(
                PathBuf::from(LOG_PATH),
                log_policy,
                Some(owner_uid),
            ) {
                Ok(file) => {
                    let _ = fs::set_permissions(LOG_PATH, fs::Permissions::from_mode(0o600));
                    Some(Arc::new(file))
                }
                Err(err) => {
                    eprintln!("[vanta-service] 初始化内核日志文件失败: {err}");
                    None
                }
            };
            let pipe = if log_sink.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            };

            let mut child = Command::new(bin)
                .arg("-d")
                .arg(config_dir)
                .arg("-f")
                .arg(config_path)
                .stdout(pipe)
                .stderr(if log_sink.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .spawn()
                .map_err(|e| t!("service.daemon.serviceStartMihomoFailedDetail", e = e))?;

            let mut log_threads = Vec::new();
            if let Some(sink) = log_sink {
                if let Some(stdout) = child.stdout.take() {
                    log_threads.push(spawn_log_reader(stdout, sink.clone(), None));
                }
                if let Some(stderr) = child.stderr.take() {
                    log_threads.push(spawn_log_reader(
                        stderr,
                        sink,
                        Some("[stderr] ".to_string()),
                    ));
                }
            }

            let pid = child.id();
            let _ = fs::write(PID_PATH, pid.to_string());
            let _ = fs::set_permissions(PID_PATH, fs::Permissions::from_mode(0o600));

            // Wait for the full startup readiness window. A child that exits at
            // any point in the window (not only the first 160ms) is a failure.
            if let Err(status) =
                wait_for_startup(&mut child, STARTUP_READINESS_WINDOW, STARTUP_POLL_INTERVAL)
            {
                let _ = fs::remove_file(PID_PATH);
                for handle in log_threads {
                    let _ = handle.join();
                }
                return Err(t!("service.daemon.exitedImmediately", status = status));
            }

            self.child = Some(child);
            self.log_threads = log_threads;
            Ok(pid)
        }
    }

    fn spawn_log_reader<R: Read + Send + 'static>(
        reader: R,
        sink: Arc<RotatingFile>,
        prefix: Option<String>,
    ) -> JoinHandle<()> {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let text = line.trim_end_matches(['\r', '\n']);
                        if text.is_empty() {
                            continue;
                        }
                        let entry = match prefix {
                            Some(ref prefix) => format!("{prefix}{text}"),
                            None => text.to_string(),
                        };
                        let _ = sink.append_line(&entry);
                    }
                }
            }
        })
    }

    impl Drop for ManagedCore {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn is_installed_core_comm(comm: &str) -> bool {
        comm.trim() == INSTALLED_CORE_PATH
    }

    #[cfg(target_os = "macos")]
    fn process_comm(pid: u32) -> Option<String> {
        Command::new("/bin/ps")
            .arg("-p")
            .arg(pid.to_string())
            .arg("-o")
            .arg("comm=")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|comm| !comm.is_empty())
    }

    #[cfg(target_os = "linux")]
    fn process_comm(pid: u32) -> Option<String> {
        let exe = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let path = exe.to_string_lossy();
        let cleaned = path.strip_suffix(" (deleted)").unwrap_or(&path).trim();
        (!cleaned.is_empty()).then(|| cleaned.to_string())
    }

    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    fn process_comm(_pid: u32) -> Option<String> {
        None
    }

    /// True only for the service-installed core binary. Checking the exact path
    /// avoids signaling an unrelated process that reused a recorded PID or a
    /// user-mode sidecar that also happens to be named mihomo.
    fn pid_is_installed_core(pid: u32) -> bool {
        process_comm(pid).is_some_and(|comm| is_installed_core_comm(&comm))
    }

    /// Parses `ps -axo pid=,comm=` output into PIDs whose executable is exactly
    /// the service-installed core (paths contain spaces, so split only the PID
    /// off).
    #[cfg(any(target_os = "macos", test))]
    fn parse_installed_core_pids(ps_output: &str) -> Vec<u32> {
        ps_output
            .lines()
            .filter_map(|line| {
                let (pid, comm) = line.trim().split_once(char::is_whitespace)?;
                if !is_installed_core_comm(comm) {
                    return None;
                }
                pid.parse::<u32>().ok()
            })
            .collect()
    }

    /// Wait up to `grace` for the child to exit on its own.
    fn wait_for_exit(child: &mut Child, grace: Duration) -> bool {
        let deadline = std::time::Instant::now() + grace;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => return false,
            }
        }
    }

    /// Wait up to `window` for a freshly spawned child to prove it stays alive.
    /// Returns `Err(exit_status)` if the child exits at any point during that
    /// window, otherwise `Ok(())` when the window elapses with it still running.
    fn wait_for_startup(
        child: &mut Child,
        window: Duration,
        poll_interval: Duration,
    ) -> Result<(), ExitStatus> {
        let deadline = Instant::now() + window;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Err(status),
                Ok(None) => {}
                Err(_) => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(now);
            let sleep_for = poll_interval.min(remaining);
            if !sleep_for.is_zero() {
                std::thread::sleep(sleep_for);
            }
        }
    }

    fn signal_pid(pid: u32, signal: &str) {
        let _ = Command::new("/bin/kill")
            .args([signal, &pid.to_string()])
            .status();
    }

    fn cleanup_stale_pid() {
        let recorded_pid = fs::read_to_string(PID_PATH)
            .ok()
            .and_then(|raw| raw.trim().parse::<u32>().ok());
        if let Some(pid) = recorded_pid.filter(|pid| pid_is_installed_core(*pid)) {
            signal_pid(pid, "-TERM");
        }
        let _ = fs::remove_file(PID_PATH);
    }

    /// Terminate every process running the service-installed core binary.
    ///
    /// Replacement of the daemon (launchctl bootout) only sends SIGTERM to the
    /// daemon itself; an older daemon without a shutdown handler (or a worker
    /// killed mid-flight) can leave its root Mihomo child orphaned, still bound
    /// to the controller/proxy ports. Matching the exact installed binary path
    /// keeps this from touching user-mode sidecars or unrelated processes.
    #[cfg(target_os = "macos")]
    fn list_orphan_core_pids() -> Vec<u32> {
        let output = match Command::new("/bin/ps")
            .args(["-axo", "pid=,comm="])
            .output()
        {
            Ok(output) if output.status.success() => output,
            _ => return Vec::new(),
        };
        parse_installed_core_pids(&String::from_utf8_lossy(&output.stdout))
    }

    #[cfg(target_os = "linux")]
    fn list_orphan_core_pids() -> Vec<u32> {
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut pids = Vec::new();
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if pid_is_installed_core(pid) {
                pids.push(pid);
            }
        }
        pids
    }

    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    fn list_orphan_core_pids() -> Vec<u32> {
        Vec::new()
    }

    /// Poll until every PID has exited or `grace` elapses, returning the PIDs
    /// still alive so the caller can escalate to SIGKILL only for those.
    fn wait_for_orphan_exit<F: Fn(u32) -> bool>(
        pids: &[u32],
        grace: Duration,
        is_alive: F,
    ) -> Vec<u32> {
        let deadline = Instant::now() + grace;
        loop {
            let alive: Vec<u32> = pids.iter().copied().filter(|pid| is_alive(*pid)).collect();
            if alive.is_empty() || Instant::now() >= deadline {
                return alive;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let sleep_for = Duration::from_millis(25).min(remaining);
            if !sleep_for.is_zero() {
                std::thread::sleep(sleep_for);
            }
        }
    }

    fn kill_orphan_cores() {
        let pids = list_orphan_core_pids();
        if pids.is_empty() {
            return;
        }
        for pid in &pids {
            signal_pid(*pid, "-TERM");
        }
        let remaining = wait_for_orphan_exit(&pids, Duration::from_secs(3), pid_is_installed_core);
        for pid in remaining {
            signal_pid(pid, "-KILL");
        }
    }

    fn shutdown_signal_set() -> libc::sigset_t {
        let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
        unsafe {
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::sigaddset(&mut set, libc::SIGINT);
        }
        set
    }

    /// Block shutdown signals in the calling thread (and every thread spawned
    /// afterwards) so only the dedicated `sigwait` thread handles them.
    fn block_shutdown_signals() {
        let set = shutdown_signal_set();
        unsafe {
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
    }

    /// Gracefully stop the managed child when launchd boots the daemon out
    /// (SIGTERM/SIGINT) instead of letting Rust teardown be skipped.
    fn spawn_shutdown_handler(state: Arc<Mutex<ManagedCore>>) {
        std::thread::spawn(move || {
            let set = shutdown_signal_set();
            let mut sig: libc::c_int = 0;
            if unsafe { libc::sigwait(&set, &mut sig) } != 0 {
                return;
            }
            let mut core = state.lock().unwrap_or_else(|err| err.into_inner());
            core.stop();
            drop(core);
            let _ = fs::remove_file(SOCKET_PATH);
            unsafe { libc::_exit(0) };
        });
    }

    fn load_policy() -> Result<ServicePolicy, String> {
        let metadata = fs::metadata(POLICY_PATH).map_err(|e| {
            t!(
                "service.daemon.readServicePolicyFailed",
                POLICY_PATH = POLICY_PATH,
                e = e
            )
        })?;
        if metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
            return Err(t!(
                "service.daemon.servicePolicyFileOwnership",
                POLICY_PATH = POLICY_PATH
            ));
        }
        let contents = fs::read_to_string(POLICY_PATH).map_err(|e| {
            t!(
                "service.daemon.readServicePolicyFailed",
                POLICY_PATH = POLICY_PATH,
                e = e
            )
        })?;
        let policy: ServicePolicy = serde_json::from_str(&contents)
            .map_err(|e| t!("service.daemon.parseServicePolicyFailed", e = e))?;
        if policy.allowed_bin_roots.is_empty() {
            return Err(t!("service.daemon.servicePolicyNoCoreDir"));
        }
        Ok(policy)
    }

    #[cfg(target_os = "macos")]
    fn peer_uid(stream: &UnixStream) -> Option<u32> {
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        let result_code = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        if result_code == 0 {
            Some(uid)
        } else {
            None
        }
    }

    #[cfg(target_os = "linux")]
    fn peer_uid(stream: &UnixStream) -> Option<u32> {
        use std::mem;
        let mut cred: libc::ucred = unsafe { mem::zeroed() };
        let mut size = mem::size_of::<libc::ucred>() as libc::socklen_t;
        let result_code = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut _ as *mut libc::c_void,
                &mut size,
            )
        };
        if result_code == 0 {
            Some(cred.uid)
        } else {
            None
        }
    }

    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    fn peer_uid(_stream: &UnixStream) -> Option<u32> {
        None
    }

    fn canonical(path: &str) -> Result<PathBuf, String> {
        fs::canonicalize(path).map_err(|e| t!("service.daemon.invalidPath", path = path, e = e))
    }

    /// Atomically write a bounded stream to `dir/name` as a root-owned 0600 file.
    fn write_root_owned_reader<R: Read>(
        dir: &Path,
        name: &str,
        mut reader: R,
        max_bytes: u64,
    ) -> Result<(), String> {
        let target = dir.join(name);
        let staging_path = dir.join(format!(".{name}.tmp.{}", uuid::Uuid::new_v4().simple()));
        let write_res = (|| -> Result<(), String> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&staging_path)
                .map_err(|e| t!("service.daemon.createServiceFileFailed", name = name, e = e))?;
            fs::set_permissions(&staging_path, fs::Permissions::from_mode(0o600)).map_err(|e| {
                t!(
                    "service.daemon.setServiceFilePermissionsFailed",
                    name = name,
                    e = e
                )
            })?;
            let copied = std::io::copy(&mut reader.by_ref().take(max_bytes + 1), &mut file)
                .map_err(|e| t!("service.daemon.writeServiceFileFailed", name = name, e = e))?;
            if copied > max_bytes {
                return Err(t!("service.daemon.serviceFileTooLarge", name = name));
            }
            file.sync_all()
                .map_err(|e| t!("service.daemon.flushServiceFileFailed", name = name, e = e))?;
            drop(file);
            fs::rename(&staging_path, &target).map_err(|e| {
                t!(
                    "service.daemon.replaceServiceFileFailed",
                    name = name,
                    e = e
                )
            })?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&staging_path);
            return Err(err);
        }
        Ok(())
    }

    /// Open `path` as a regular file without following symlinks.
    fn open_regular_no_follow(path: &Path) -> std::io::Result<(fs::File, fs::Metadata)> {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                t!("service.daemon.notRegularFile"),
            ));
        }
        Ok((file, metadata))
    }

    fn too_large_error() -> std::io::Error {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            t!("service.daemon.fileTooLargeLimit"),
        )
    }

    /// Open `path` without following symlinks and read at most `max_bytes`.
    fn read_bounded_no_follow(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
        let (file, metadata) = open_regular_no_follow(path)?;
        if metadata.len() > max_bytes {
            return Err(too_large_error());
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(max_bytes + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(too_large_error());
        }
        Ok(bytes)
    }

    /// Create (or re-assert) the root-owned 0700 Mihomo home directory used for
    /// both the sanitized runtime config and the copied geodata. Mihomo runs with
    /// `-d ROOT_DATA_DIR`, so the config must live inside it for `/configs` hot
    /// reload to accept the path.
    fn ensure_root_data_dir() -> Result<PathBuf, String> {
        let data_dir = PathBuf::from(ROOT_DATA_DIR);
        fs::create_dir_all(&data_dir).map_err(|e| {
            t!(
                "service.daemon.createServiceDataDirFailed",
                ROOT_DATA_DIR = ROOT_DATA_DIR,
                e = e
            )
        })?;
        fs::set_permissions(&data_dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| t!("service.daemon.setServiceDataDirPermissionsFailed", e = e))?;
        Ok(data_dir)
    }

    /// Read the user-written runtime config, strip every privileged/profile-controlled
    /// key, and write a root-owned copy inside the root `-d` home (`ROOT_DATA_DIR`)
    /// that Mihomo actually loads. This closes the TOCTOU window on the user-writable
    /// app data file and keeps the root process from honoring profile-supplied
    /// privileged settings. Keeping it in `ROOT_DATA_DIR` also lets the controller
    /// accept it as a hot-reload config path.
    fn prepare_root_config(config_path: &Path) -> Result<PathBuf, String> {
        let raw_bytes = read_bounded_no_follow(config_path, MAX_CONFIG_BYTES)
            .map_err(|e| t!("service.daemon.readRuntimeConfigFailed", e = e))?;
        let contents =
            String::from_utf8(raw_bytes).map_err(|_| t!("service.daemon.runtimeConfigNotUtf8"))?;
        let sanitized = vanta_lib::sanitize_runtime_yaml(&contents)?;
        let data_dir = ensure_root_data_dir()?;
        sync_remote_snapshots(config_path, &data_dir, &sanitized)?;
        write_root_owned_reader(
            &data_dir,
            "runtime.yaml",
            sanitized.as_bytes(),
            MAX_CONFIG_BYTES,
        )?;
        Ok(PathBuf::from(ROOT_CONFIG_PATH))
    }

    fn write_root_owned_snapshot(
        data_dir: &Path,
        rel_path: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        let target = data_dir.join(rel_path);
        let Some(parent) = target.parent() else {
            return Err(t!(
                "service.daemon.invalidPath",
                path = rel_path,
                e = "no parent"
            ));
        };
        fs::create_dir_all(parent).map_err(|e| {
            t!(
                "service.daemon.createServiceDirFailed",
                INSTALL_DIR = parent.display(),
                e = e
            )
        })?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("snapshot");
        let staging_path = parent.join(format!(".{name}.tmp.{}", uuid::Uuid::new_v4().simple()));
        let write_res = (|| -> Result<(), String> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&staging_path)
                .map_err(|e| t!("service.daemon.createServiceFileFailed", name = name, e = e))?;
            file.write_all(bytes)
                .map_err(|e| t!("service.daemon.writeServiceFileFailed", name = name, e = e))?;
            file.sync_all()
                .map_err(|e| t!("service.daemon.flushServiceFileFailed", name = name, e = e))?;
            drop(file);
            fs::rename(&staging_path, &target).map_err(|e| {
                t!(
                    "service.daemon.replaceServiceFileFailed",
                    name = name,
                    e = e
                )
            })?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&staging_path);
            return Err(err);
        }
        Ok(())
    }

    fn sync_remote_snapshots(
        config_path: &Path,
        data_dir: &Path,
        sanitized: &str,
    ) -> Result<(), String> {
        let root: serde_yaml_ng::Value = serde_yaml_ng::from_str(sanitized)
            .map_err(|e| t!("service.daemon.readRuntimeConfigFailed", e = e))?;
        let mut keep: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut http_keep: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(providers) = root
            .get("rule-providers")
            .and_then(|value| value.as_mapping())
        {
            let source_base = config_path.parent().ok_or_else(|| {
                t!(
                    "service.daemon.invalidPath",
                    path = config_path.display().to_string(),
                    e = "no parent"
                )
            })?;
            for provider in providers.values() {
                let Some(map) = provider.as_mapping() else {
                    continue;
                };
                let provider_type = map
                    .get(serde_yaml_ng::Value::from("type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let rel_path = map
                    .get(serde_yaml_ng::Value::from("path"))
                    .and_then(|v| v.as_str());
                if provider_type != "file" {
                    if let Some(rel) = rel_path.filter(|rel| rel.starts_with("providers/http/")) {
                        http_keep.insert(rel.to_string());
                    }
                    continue;
                }
                let Some(rel_path) = rel_path else {
                    continue;
                };
                if !vanta_lib::is_remote_snapshot_provider_path(rel_path) {
                    return Err(t!(
                        "service.daemon.invalidPath",
                        path = rel_path,
                        e = "unsafe snapshot path"
                    ));
                }
                let expected_sha = rel_path
                    .rsplit('/')
                    .next()
                    .and_then(|file| file.split_once('.'))
                    .map(|(sha, _)| sha.to_string())
                    .unwrap_or_default();
                let source = source_base.join(rel_path);
                let canonical_source = fs::canonicalize(&source)
                    .map_err(|e| e.to_string())
                    .map_err(|e| t!("service.daemon.readRuntimeConfigFailed", e = e))?;
                let canonical_root = fs::canonicalize(source_base.join("sources"))
                    .map_err(|e| e.to_string())
                    .map_err(|e| t!("service.daemon.readRuntimeConfigFailed", e = e))?;
                if !canonical_source.starts_with(&canonical_root) {
                    return Err(t!(
                        "service.daemon.invalidPath",
                        path = rel_path,
                        e = "snapshot escapes sources directory"
                    ));
                }
                let bytes = read_bounded_no_follow(&source, 16 * 1024 * 1024)
                    .map_err(|e| t!("service.daemon.readRuntimeConfigFailed", e = e))?;
                if vanta_lib::sha256_hex(&bytes) != expected_sha {
                    return Err(t!("service.daemon.integrityCheckFailed", label = rel_path));
                }
                write_root_owned_snapshot(data_dir, rel_path, &bytes)?;
                keep.insert(rel_path.to_string());
            }
        }
        fn prune_old(
            dir: &Path,
            data_dir: &Path,
            keep: &std::collections::HashSet<String>,
            depth: usize,
        ) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if depth > 0 {
                        prune_old(&path, data_dir, keep, depth - 1);
                    }
                    let _ = fs::remove_dir(&path);
                } else if let Ok(rel) = path.strip_prefix(data_dir) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    if !keep.contains(&rel) {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
        let sources_dir = data_dir.join("sources");
        prune_old(&sources_dir, data_dir, &keep, 2);
        let http_dir = data_dir.join("providers/http");
        prune_old(&http_dir, data_dir, &http_keep, 1);
        Ok(())
    }

    /// Validate a client-supplied config path against the policy: it must
    /// canonicalize to exactly `policy.config_path`. Shared by Start and Reload.
    fn validate_config_path(policy: &ServicePolicy, config_path: &str) -> Result<PathBuf, String> {
        let config = canonical(config_path)?;
        let expected_config = canonical(&policy.config_path)?;
        if config != expected_config {
            return Err(t!(
                "service.daemon.configFileOutsideAllowed",
                arg0 = config.display()
            ));
        }
        if !config.is_file() {
            return Err(t!(
                "service.daemon.configFileNotFound",
                arg0 = config.display()
            ));
        }
        Ok(config)
    }

    fn validate_start_paths(
        policy: &ServicePolicy,
        bin_path: &str,
        config_dir: &str,
        config_path: &str,
    ) -> Result<(PathBuf, PathBuf, PathBuf), String> {
        let bin = canonical(bin_path)?;
        let metadata =
            fs::metadata(&bin).map_err(|e| t!("service.daemon.readMihomoMetadataFailed", e = e))?;
        if !metadata.is_file() {
            return Err(t!("service.daemon.binaryNotAFile", arg0 = bin.display()));
        }
        let file_name = bin
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_lowercase();
        if !file_name.contains("mihomo") {
            return Err(t!("service.daemon.refuseNonMihomoBinary"));
        }

        let mut allowed = false;
        for root in &policy.allowed_bin_roots {
            if let Ok(root_path) = fs::canonicalize(root) {
                if bin.starts_with(&root_path) {
                    allowed = true;
                    break;
                }
            }
        }
        if !allowed {
            return Err(t!(
                "service.daemon.corePathOutsideAllowed",
                arg0 = bin.display()
            ));
        }
        if policy.enforce_root_owner && (metadata.uid() != 0 || metadata.mode() & 0o022 != 0) {
            return Err(t!("service.daemon.coreNotRootOwned", arg0 = bin.display()));
        }

        let config_directory = canonical(config_dir)?;
        let expected_dir = canonical(&policy.config_dir)?;
        if config_directory != expected_dir {
            return Err(t!(
                "service.daemon.configDirOutsideAllowed",
                arg0 = config_directory.display()
            ));
        }

        let config = validate_config_path(policy, config_path)?;

        Ok((bin, config_directory, config))
    }

    fn sync_geodata_into_dir(source_dir: &Path, data_dir: &Path) -> Result<(), String> {
        for name in GEODATA_FILES {
            let source = source_dir.join(name);
            let (file, metadata) = match open_regular_no_follow(&source) {
                Ok(pair) => pair,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    match fs::remove_file(data_dir.join(name)) {
                        Ok(()) => {}
                        Err(rm_err) if rm_err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(rm_err) => {
                            return Err(t!(
                                "service.daemon.replaceServiceFileFailed",
                                name = name,
                                e = rm_err
                            ));
                        }
                    }
                    continue;
                }
                Err(err)
                    if err.kind() == std::io::ErrorKind::InvalidInput
                        || err.raw_os_error() == Some(libc::ELOOP) =>
                {
                    continue;
                }
                Err(err) => {
                    return Err(t!(
                        "service.daemon.openGeoDataFailed",
                        name = name,
                        err = err
                    ))
                }
            };
            if metadata.len() > MAX_GEODATA_BYTES {
                continue;
            }
            write_root_owned_reader(data_dir, name, file, MAX_GEODATA_BYTES)?;
        }
        Ok(())
    }

    /// Copy user-provided Geo databases into a root-owned data dir so the root
    /// Mihomo process never reads files from the user-writable app data directory.
    fn prepare_root_data_dir(source_dir: &Path) -> Result<PathBuf, String> {
        let data_dir = ensure_root_data_dir()?;
        sync_geodata_into_dir(source_dir, &data_dir)?;
        Ok(data_dir)
    }

    fn language_from_request(value: &serde_json::Value) -> vanta_lib::i18n::Language {
        value
            .get("language")
            .and_then(|item| item.as_str())
            .map(vanta_lib::i18n::Language::from_code)
            .unwrap_or(vanta_lib::i18n::Language::ZhCn)
    }

    fn handle_client(
        mut stream: UnixStream,
        state: &Arc<Mutex<ManagedCore>>,
        policy: &ServicePolicy,
        config_sync_lock: &Arc<Mutex<()>>,
    ) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let authorized = matches!(peer_uid(&stream), Some(uid) if uid == policy.owner_uid);
        if !authorized {
            let response = Response::failure(t!("service.daemon.unauthorizedClient"));
            if let Ok(json) = serde_json::to_string(&response) {
                let _ = writeln!(stream, "{json}");
                let _ = stream.flush();
            }
            return;
        }

        const MAX_REQUEST_BYTES: usize = 64 * 1024;
        let mut line = String::new();
        let read_res = {
            let mut reader = BufReader::new(&stream).take((MAX_REQUEST_BYTES + 1) as u64);
            reader.read_line(&mut line)
        };
        if line.len() > MAX_REQUEST_BYTES {
            let response = Response::failure(t!("service.daemon.requestBodyTooLarge"));
            if let Ok(json) = serde_json::to_string(&response) {
                let _ = writeln!(stream, "{json}");
                let _ = stream.flush();
            }
            return;
        }

        let response = match read_res {
            Ok(0) => return,
            Ok(_) => {
                // The app forwards its active UI language with every request; apply it
                // to this worker thread only so concurrent clients cannot interleave.
                let parsed = serde_json::from_str::<serde_json::Value>(line.trim());
                let language = parsed
                    .as_ref()
                    .map(language_from_request)
                    .unwrap_or(vanta_lib::i18n::Language::ZhCn);
                vanta_lib::i18n::with_language(language, || {
                    match parsed.and_then(serde_json::from_value::<Request>) {
                        Ok(Request::Ping) | Ok(Request::Status) => {
                            let mut core = state.lock().unwrap_or_else(|err| err.into_inner());
                            let (running, pid) = core.is_running();
                            Response::success(running, pid)
                        }
                        Ok(Request::Stop) => {
                            let mut core = state.lock().unwrap_or_else(|err| err.into_inner());
                            core.stop();
                            Response::success(false, None)
                        }
                        Ok(Request::Reload { config_path }) => {
                            let reload_result = (|| -> Result<(), String> {
                                let _sync_guard = config_sync_lock
                                    .lock()
                                    .unwrap_or_else(|err| err.into_inner());
                                let config = validate_config_path(policy, &config_path)?;
                                let config_dir = canonical(&policy.config_dir)?;
                                prepare_root_data_dir(&config_dir)?;
                                prepare_root_config(&config)?;
                                Ok(())
                            })();
                            match reload_result {
                                Ok(()) => {
                                    let mut core =
                                        state.lock().unwrap_or_else(|err| err.into_inner());
                                    let (running, pid) = core.is_running();
                                    Response::success(running, pid)
                                }
                                Err(err) => Response::failure(err),
                            }
                        }
                        Ok(Request::Start {
                            bin_path,
                            config_dir,
                            config_path,
                            log_retention_days,
                        }) => {
                            let log_policy = LogPolicy::from_days(
                                log_retention_days.unwrap_or(DEFAULT_LOG_RETENTION_DAYS),
                            );
                            let start_result = (|| -> Result<u32, String> {
                                let _sync_guard = config_sync_lock
                                    .lock()
                                    .unwrap_or_else(|err| err.into_inner());
                                let (bin, config_directory, config) = validate_start_paths(
                                    policy,
                                    &bin_path,
                                    &config_dir,
                                    &config_path,
                                )?;
                                let root_data = prepare_root_data_dir(&config_directory)?;
                                let root_config = prepare_root_config(&config)?;
                                let mut core = state.lock().unwrap_or_else(|err| err.into_inner());
                                core.start(
                                    &bin,
                                    &root_data,
                                    &root_config,
                                    log_policy,
                                    policy.owner_uid,
                                )
                            })();
                            match start_result {
                                Ok(pid) => Response::success(true, Some(pid)),
                                Err(err) => Response::failure(err),
                            }
                        }
                        Err(e) => Response::failure(t!("service.daemon.invalidRequest", e = e)),
                    }
                })
            }
            Err(e) => Response::failure(t!("service.daemon.readRequestFailed", e = e)),
        };

        if let Ok(json) = serde_json::to_string(&response) {
            let _ = writeln!(stream, "{json}");
            let _ = stream.flush();
        }
    }

    fn prepare_runtime_paths(policy: &ServicePolicy) -> Result<UnixListener, String> {
        fs::create_dir_all(INSTALL_DIR).map_err(|e| {
            t!(
                "service.daemon.createServiceDirFailed",
                INSTALL_DIR = INSTALL_DIR,
                e = e
            )
        })?;
        fs::set_permissions(INSTALL_DIR, fs::Permissions::from_mode(0o755))
            .map_err(|e| t!("service.daemon.setServiceDirPermissionsFailed", e = e))?;

        let _ = fs::remove_file(SOCKET_PATH);
        let listener = UnixListener::bind(SOCKET_PATH).map_err(|e| {
            t!(
                "service.daemon.bindServiceSocketFailed",
                SOCKET_PATH = SOCKET_PATH,
                e = e
            )
        })?;
        fs::set_permissions(SOCKET_PATH, fs::Permissions::from_mode(0o600))
            .map_err(|e| t!("service.daemon.setSocketPermissionsFailed", e = e))?;

        let socket_c =
            CString::new(SOCKET_PATH).map_err(|_| t!("service.daemon.socketPathInvalidChars"))?;
        let chown_rc =
            unsafe { libc::chown(socket_c.as_ptr(), policy.owner_uid, !0u32 as libc::gid_t) };
        if chown_rc != 0 {
            return Err(t!(
                "service.daemon.setSocketOwnerFailed",
                arg0 = std::io::Error::last_os_error()
            ));
        }

        Ok(listener)
    }

    pub fn run() {
        let policy = match load_policy() {
            Ok(policy) => policy,
            Err(err) => {
                eprintln!("[vanta-service] {err}");
                std::process::exit(1);
            }
        };

        // Block signals before spawning any threads so only the shutdown
        // handler's sigwait receives SIGTERM/SIGINT from launchd.
        block_shutdown_signals();

        let listener = match prepare_runtime_paths(&policy) {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("[vanta-service] {err}");
                std::process::exit(1);
            }
        };

        cleanup_stale_pid();
        kill_orphan_cores();
        let state = Arc::new(Mutex::new(ManagedCore::new()));
        spawn_shutdown_handler(state.clone());
        let policy = Arc::new(policy);
        let config_sync_lock = Arc::new(Mutex::new(()));

        // Bounded worker pool: local clients cannot exhaust the root process by
        // opening unbounded connections; excess connections are dropped.
        let (tx, rx) = std::sync::mpsc::sync_channel::<UnixStream>(CONNECTION_QUEUE);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..MAX_CONCURRENT_CONNECTIONS {
            let rx = rx.clone();
            let state = state.clone();
            let policy = policy.clone();
            let config_sync_lock = config_sync_lock.clone();
            std::thread::spawn(move || loop {
                let stream = {
                    let guard = rx.lock().unwrap_or_else(|err| err.into_inner());
                    guard.recv()
                };
                match stream {
                    Ok(stream) => handle_client(stream, &state, &policy, &config_sync_lock),
                    Err(_) => break,
                }
            });
        }

        for stream in listener.incoming().flatten() {
            let _ = tx.try_send(stream);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn copies_all_managed_geodata_files() {
            assert!(GEODATA_FILES.contains(&"geoip.metadb"));
            assert!(GEODATA_FILES.contains(&"geosite.dat"));
            assert!(GEODATA_FILES.contains(&"ASN.mmdb"));
        }

        #[test]
        fn sync_remote_snapshots_verifies_sha_and_prunes_old_files() {
            let root = temp_dir("snapshot-sync");
            let user_data = root.join("app");
            let root_data = root.join("root");
            let sha = vanta_lib::sha256_hex(b"payload:\n  - DOMAIN,a.example\n");
            let rel = format!("sources/src-aaaaaaaaaaaa/demo/{sha}.yaml");
            let source = user_data.join(&rel);
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::write(&source, b"payload:\n  - DOMAIN,a.example\n").unwrap();
            let config_path = user_data.join("runtime.yaml");
            fs::write(&config_path, "rules: []\n").unwrap();
            let sanitized = format!(
                "rule-providers:\n  vanta-remote-src-aaaaaaaaaaaa__demo:\n    type: file\n    behavior: classical\n    format: yaml\n    path: {rel}\n"
            );
            let old = root_data.join("sources/src-bbbbbbbbbbbb/old/old.yaml");
            fs::create_dir_all(old.parent().unwrap()).unwrap();
            fs::write(&old, b"old").unwrap();

            sync_remote_snapshots(&config_path, &root_data, &sanitized).unwrap();
            assert_eq!(
                fs::read(root_data.join(&rel)).unwrap(),
                b"payload:\n  - DOMAIN,a.example\n"
            );
            assert!(!old.exists());

            fs::write(&source, b"tampered").unwrap();
            assert!(sync_remote_snapshots(&config_path, &root_data, &sanitized).is_err());
            let _ = fs::remove_dir_all(root);
        }

        #[test]
        fn sync_geodata_into_dir_removes_stale_files_absent_from_source() {
            let root = std::env::temp_dir()
                .join(format!("vanta-service-geodata-sync-{}", std::process::id()));
            let source_dir = root.join("source");
            let data_dir = root.join("data");
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&source_dir).unwrap();
            fs::create_dir_all(&data_dir).unwrap();

            fs::write(source_dir.join("geoip.metadb"), b"geoip-v1").unwrap();
            fs::write(source_dir.join("ASN.mmdb"), b"asn-v1").unwrap();
            sync_geodata_into_dir(&source_dir, &data_dir).unwrap();
            assert_eq!(
                fs::read(data_dir.join("geoip.metadb")).unwrap(),
                b"geoip-v1"
            );
            assert_eq!(fs::read(data_dir.join("ASN.mmdb")).unwrap(), b"asn-v1");

            fs::remove_file(source_dir.join("ASN.mmdb")).unwrap();
            sync_geodata_into_dir(&source_dir, &data_dir).unwrap();
            assert!(data_dir.join("geoip.metadb").exists());
            assert!(!data_dir.join("ASN.mmdb").exists());

            let _ = fs::remove_dir_all(&root);
        }

        #[test]
        fn request_parsing_ignores_forwarded_language() {
            let ping: Request =
                serde_json::from_str(r#"{"cmd":"ping","language":"en-US"}"#).unwrap();
            assert!(matches!(ping, Request::Ping));
            let start: Request = serde_json::from_str(
                r#"{"cmd":"start","binPath":"/x","configDir":"/y","configPath":"/z","language":"en-US"}"#,
            )
            .unwrap();
            assert!(matches!(start, Request::Start { .. }));
            let reload: Request = serde_json::from_str(
                r#"{"cmd":"reload","configPath":"/tmp/runtime.yaml","language":"en-US"}"#,
            )
            .unwrap();
            match reload {
                Request::Reload { config_path } => assert_eq!(config_path, "/tmp/runtime.yaml"),
                other => panic!("unexpected request: {other:?}"),
            }

            let en =
                serde_json::from_str::<serde_json::Value>(r#"{"cmd":"ping","language":"en-US"}"#)
                    .unwrap();
            assert_eq!(language_from_request(&en), vanta_lib::i18n::Language::EnUs);
            let missing = serde_json::from_str::<serde_json::Value>(r#"{"cmd":"ping"}"#).unwrap();
            assert_eq!(
                language_from_request(&missing),
                vanta_lib::i18n::Language::ZhCn
            );
        }

        #[test]
        fn root_config_path_is_inside_the_root_data_dir() {
            let root_config = Path::new(ROOT_CONFIG_PATH);
            assert_eq!(root_config.parent(), Some(Path::new(ROOT_DATA_DIR)));
            assert_eq!(
                root_config.file_name().and_then(|name| name.to_str()),
                Some("runtime.yaml")
            );
            assert_eq!(ROOT_CONFIG_PATH, format!("{ROOT_DATA_DIR}/runtime.yaml"));
        }

        #[test]
        fn sanitized_root_config_strips_privileged_keys() {
            let raw = "\
port: 9999
mixed-port: 7897
external-controller: 127.0.0.1:9097
secret: test-secret
external-controller-cors:
  allow-origins:
    - http://vanta.invalid
  allow-private-network: false
dns:
  listen: 0.0.0.0:53
";
            let sanitized = vanta_lib::sanitize_runtime_yaml(raw).unwrap();
            let value: serde_yaml_ng::Value = serde_yaml_ng::from_str(&sanitized).unwrap();
            assert!(value.get("port").is_none());
            assert!(value["dns"].get("listen").is_none());
            assert_eq!(
                value.get("mixed-port").and_then(|port| port.as_u64()),
                Some(7897)
            );
        }

        #[test]
        fn root_snapshot_replace_overwrites_atomically_without_temp_leftovers() {
            let dir = temp_dir("snapshot-atomic");
            fs::create_dir_all(dir.join("sources")).unwrap();
            write_root_owned_snapshot(&dir, "sources/a.yaml", b"first").unwrap();
            write_root_owned_snapshot(&dir, "sources/a.yaml", b"second").unwrap();
            assert_eq!(fs::read(dir.join("sources/a.yaml")).unwrap(), b"second");
            let leftovers: Vec<_> = fs::read_dir(dir.join("sources"))
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with('.'))
                })
                .collect();
            assert!(
                leftovers.is_empty(),
                "unexpected staging files: {leftovers:?}"
            );
            let _ = fs::remove_dir_all(dir);
        }

        #[test]
        fn reload_accepts_only_the_policy_config_path() {
            let root = temp_dir("reload-root");
            let data = temp_dir("reload-data");
            let policy = policy_for(&root, &data);
            let config = data.join("runtime.yaml");
            assert_eq!(
                validate_config_path(&policy, &config.to_string_lossy()).unwrap(),
                fs::canonicalize(&config).unwrap()
            );

            let other = data.join("other.yaml");
            fs::write(&other, "mixed-port: 7897\n").unwrap();
            let err = validate_config_path(&policy, &other.to_string_lossy()).unwrap_err();
            assert!(err.contains("配置文件不在允许范围内"), "{err}");
            let _ = fs::remove_dir_all(root);
            let _ = fs::remove_dir_all(data);
        }

        #[cfg(unix)]
        #[test]
        fn startup_wait_detects_exit_after_the_old_fixed_window() {
            let mut child = Command::new("/bin/sh")
                .args(["-c", "sleep 0.3; exit 1"])
                .spawn()
                .unwrap();
            let status = wait_for_startup(
                &mut child,
                Duration::from_millis(1500),
                Duration::from_millis(20),
            )
            .expect_err("a child exiting at 300ms must fail the readiness window");
            assert_eq!(status.code(), Some(1));
            let _ = child.wait();
        }

        #[cfg(unix)]
        #[test]
        fn startup_wait_accepts_a_long_lived_child() {
            let mut child = Command::new("/bin/sh")
                .args(["-c", "sleep 5"])
                .spawn()
                .unwrap();
            let started = Instant::now();
            assert!(wait_for_startup(
                &mut child,
                Duration::from_millis(200),
                Duration::from_millis(20)
            )
            .is_ok());
            assert!(started.elapsed() < Duration::from_secs(2));
            let _ = child.kill();
            let _ = child.wait();
        }

        #[test]
        fn orphan_wait_polls_until_exit_and_reports_only_survivors() {
            let calls = std::cell::Cell::new(0);
            let alive = wait_for_orphan_exit(&[101], Duration::from_millis(200), |_| {
                calls.set(calls.get() + 1);
                calls.get() < 3
            });
            assert!(alive.is_empty());
            assert_eq!(calls.get(), 3);

            let started = Instant::now();
            let alive =
                wait_for_orphan_exit(&[202, 303], Duration::from_millis(60), |pid| pid == 303);
            assert_eq!(alive, vec![303]);
            assert!(started.elapsed() >= Duration::from_millis(30));
        }

        #[test]
        fn parses_only_installed_core_pids_from_ps_output() {
            let installed = INSTALLED_CORE_PATH;
            let output = format!(
                "\
  101 /usr/bin/mihomo
  202 {installed}
  bogus {installed}
  303 /Applications/Vanta.app/Contents/MacOS/vanta
  404 {installed}-extra
"
            );
            assert_eq!(parse_installed_core_pids(&output), vec![202]);
        }

        fn temp_dir(tag: &str) -> PathBuf {
            let dir = std::env::temp_dir()
                .join(format!("vanta-service-test-{tag}-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn policy_for(root: &Path, dir: &Path) -> ServicePolicy {
            let bin_dir = dir.join("bin");
            fs::create_dir_all(&bin_dir).unwrap();
            let runtime = dir.join("runtime.yaml");
            fs::write(&runtime, "mixed-port: 7897\n").unwrap();
            ServicePolicy {
                owner_uid: 501,
                allowed_bin_roots: vec![root.to_string_lossy().to_string()],
                enforce_root_owner: false,
                config_dir: dir.to_string_lossy().to_string(),
                config_path: runtime.to_string_lossy().to_string(),
            }
        }

        #[test]
        fn accepts_binary_under_allowed_root_and_exact_config() {
            let root = temp_dir("allowed");
            let data = temp_dir("data");
            let policy = policy_for(&root, &data);
            let bin = root.join("mihomo-aarch64");
            fs::write(&bin, b"fake").unwrap();

            let result = validate_start_paths(
                &policy,
                &bin.to_string_lossy(),
                &data.to_string_lossy(),
                &data.join("runtime.yaml").to_string_lossy(),
            );
            assert!(result.is_ok(), "{result:?}");
            let _ = fs::remove_dir_all(root);
            let _ = fs::remove_dir_all(data);
        }

        #[test]
        fn rejects_binary_outside_allowed_root() {
            let root = temp_dir("allowed");
            let other = temp_dir("other");
            let data = temp_dir("data");
            let policy = policy_for(&root, &data);
            let bin = other.join("mihomo");
            fs::write(&bin, b"fake").unwrap();

            let err = validate_start_paths(
                &policy,
                &bin.to_string_lossy(),
                &data.to_string_lossy(),
                &data.join("runtime.yaml").to_string_lossy(),
            )
            .unwrap_err();
            assert!(err.contains("不在允许目录内"), "{err}");
            let _ = fs::remove_dir_all(root);
            let _ = fs::remove_dir_all(other);
            let _ = fs::remove_dir_all(data);
        }

        #[test]
        fn rejects_config_outside_expected_path() {
            let root = temp_dir("allowed");
            let data = temp_dir("data");
            let policy = policy_for(&root, &data);
            let bin = root.join("mihomo");
            fs::write(&bin, b"fake").unwrap();
            let other_config = data.join("other.yaml");
            fs::write(&other_config, "mixed-port: 1\n").unwrap();

            let err = validate_start_paths(
                &policy,
                &bin.to_string_lossy(),
                &data.to_string_lossy(),
                &other_config.to_string_lossy(),
            )
            .unwrap_err();
            assert!(err.contains("配置文件不在允许范围内"), "{err}");
            let _ = fs::remove_dir_all(root);
            let _ = fs::remove_dir_all(data);
        }

        #[test]
        fn read_bounded_rejects_oversize_symlinks_and_directories() {
            let dir = temp_dir("bounded");
            let file = dir.join("data.bin");
            fs::write(&file, vec![0u8; 64]).unwrap();
            assert_eq!(read_bounded_no_follow(&file, 64).unwrap().len(), 64);
            assert!(read_bounded_no_follow(&file, 32).is_err());

            let link = dir.join("link.bin");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            let err = read_bounded_no_follow(&link, 1024).unwrap_err();
            assert_eq!(err.raw_os_error(), Some(libc::ELOOP));

            let nested = dir.join("not-a-file");
            fs::create_dir(&nested).unwrap();
            assert!(read_bounded_no_follow(&nested, 1024).is_err());
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn writes_root_owned_file_with_limits_and_permissions() {
            let dir = temp_dir("writer");
            write_root_owned_reader(&dir, "config.yaml", &b"mixed-port: 7897\n"[..], 1024).unwrap();
            let path = dir.join("config.yaml");
            assert_eq!(fs::read_to_string(&path).unwrap(), "mixed-port: 7897\n");
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );

            assert!(write_root_owned_reader(&dir, "big.bin", &vec![0u8; 64][..], 32).is_err());
            assert!(!dir.join("big.bin").exists());
            let leftovers = fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
                .count();
            assert_eq!(leftovers, 0);
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

fn main() {
    #[cfg(unix)]
    unix_daemon::run();
}
