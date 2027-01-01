use crate::core::models::{LogExport, LogRecord};
use crate::t;
use chrono::{DateTime, Local};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_LOG_RETENTION_DAYS: u32 = 7;
const MAX_MESSAGE_BYTES: usize = 16 * 1024;

/// Retention policy shared by the app log store and the macOS service helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogPolicy {
    pub retention_days: u32,
}

impl LogPolicy {
    pub fn from_days(retention_days: u32) -> Self {
        Self {
            retention_days: retention_days.clamp(1, 365),
        }
    }

    fn normalized(self) -> Self {
        Self::from_days(self.retention_days)
    }
}

struct WriterState {
    file: Option<File>,
    /// Local calendar day the active file belongs to (`YYYY-MM-DD`).
    day: String,
    retention_days: u32,
}

/// Append-only file that rotates once per local calendar day.
///
/// The active file stays at `path` (e.g. `mihomo.log`). On the first write of a
/// new day, the finished file is renamed to a date archive
/// (`mihomo-YYYYMMDD.log`) and a fresh active file is opened. Archives older
/// than the retention window are deleted. There is deliberately no per-file or
/// total byte cap: a single day's file keeps growing until the date changes.
pub struct RotatingFile {
    path: PathBuf,
    /// Optional Unix owner for the active file and every rotated archive. The
    /// privileged service writes its log as root; transferring ownership to the
    /// installing user (mode stays 0600) lets the non-root GUI tail the file
    /// without loosening it to other local accounts.
    owner_uid: Option<u32>,
    state: Mutex<WriterState>,
}

impl RotatingFile {
    pub fn new(path: PathBuf, policy: LogPolicy) -> io::Result<Self> {
        Self::with_owner(path, policy, None)
    }

    pub fn with_owner(
        path: PathBuf,
        policy: LogPolicy,
        owner_uid: Option<u32>,
    ) -> io::Result<Self> {
        let policy = policy.normalized();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = open_append(&path)?;
        apply_owner(&file, owner_uid);
        let day = file_day(&file).unwrap_or_else(today_string);
        let rotating = Self {
            path,
            owner_uid,
            state: Mutex::new(WriterState {
                file: Some(file),
                day,
                retention_days: policy.retention_days,
            }),
        };
        {
            let mut state = rotating.state.lock().unwrap_or_else(|err| err.into_inner());
            rotating.prune_locked(&mut state, SystemTime::now())?;
        }
        Ok(rotating)
    }

    pub fn append_line(&self, line: &str) -> io::Result<()> {
        self.append_line_at(line, Local::now())
    }

    fn append_line_at(&self, line: &str, now: DateTime<Local>) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        if !line.ends_with('\n') {
            bytes.push(b'\n');
        }

        let today = now.format("%Y-%m-%d").to_string();
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if state.file.is_none() {
            let file = open_append(&self.path)?;
            apply_owner(&file, self.owner_uid);
            state.day = file_day(&file).unwrap_or_else(|| today.clone());
            state.file = Some(file);
        }

        if state.day != today {
            let has_content = fs::metadata(&self.path)
                .map(|meta| meta.len() > 0)
                .unwrap_or(false);
            if has_content {
                self.rotate_locked(&mut state, &today)?;
            } else {
                state.day = today;
            }
        }

        let file = state
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other(t!("core.logging.logFileNotOpen")))?;
        file.write_all(&bytes)
    }

    fn rotate_locked(&self, state: &mut WriterState, today: &str) -> io::Result<()> {
        state.file.take();
        if self.path.exists() {
            let archive = self.next_archive_path(&state.day);
            fs::rename(&self.path, archive)?;
        }
        let file = open_append(&self.path)?;
        apply_owner(&file, self.owner_uid);
        state.file = Some(file);
        state.day = today.to_string();
        self.prune_locked(state, SystemTime::now())
    }

    fn next_archive_path(&self, day: &str) -> PathBuf {
        let stem = self
            .path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("log");
        let extension = self
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("log");
        let compact_day = day.replace('-', "");
        let mut sequence = 0u32;
        loop {
            let suffix = if sequence == 0 {
                String::new()
            } else {
                format!("-{sequence}")
            };
            let candidate = self
                .path
                .with_file_name(format!("{stem}-{compact_day}{suffix}.{extension}"));
            if !candidate.exists() {
                return candidate;
            }
            sequence = sequence.saturating_add(1);
        }
    }

    fn is_archive_name(&self, name: &str) -> bool {
        let active_name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if name == active_name {
            return false;
        }
        let stem = self
            .path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default();
        if name.starts_with(&format!("{stem}-")) && name.ends_with(".log") {
            return true;
        }
        name.strip_prefix(&format!("{active_name}."))
            .map(|suffix| !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit()))
            .unwrap_or(false)
    }

    fn archive_files(&self) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
        let Some(parent) = self.path.parent() else {
            return Ok(Vec::new());
        };
        let entries = match fs::read_dir(parent) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let mut archives = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if self.is_archive_name(name) {
                match entry.metadata() {
                    Ok(meta) => archives.push((entry.path(), meta)),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
        }
        Ok(archives)
    }

    fn sorted_archives_oldest_first(&self) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
        let mut archives = self.archive_files()?;
        archives.sort_by(|left, right| {
            modified_time(&left.1)
                .cmp(&modified_time(&right.1))
                .then_with(|| left.0.cmp(&right.0))
        });
        Ok(archives)
    }

    fn prune_locked(&self, state: &mut WriterState, now: SystemTime) -> io::Result<()> {
        let cutoff = now.checked_sub(Duration::from_secs(
            u64::from(state.retention_days).saturating_mul(24 * 60 * 60),
        ));
        for (path, meta) in self.archive_files()? {
            let expired = cutoff
                .zip(meta.modified().ok())
                .map(|(cutoff, modified)| modified < cutoff)
                .unwrap_or(false);
            if expired {
                remove_if_exists(&path)?;
            }
        }
        Ok(())
    }

    /// Returns up to `limit` non-empty lines, newest first.
    pub fn read_last_lines(&self, limit: usize) -> io::Result<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let _state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        let mut paths = vec![self.path.clone()];
        let mut archives = self.sorted_archives_oldest_first()?;
        archives.reverse();
        paths.extend(archives.into_iter().map(|(path, _)| path));

        let mut lines = Vec::new();
        for path in paths {
            if lines.len() >= limit {
                break;
            }
            let bytes = match read_tail_bytes(&path, 8 * 1024 * 1024) {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err),
            };
            let text = String::from_utf8_lossy(&bytes);
            for line in text.lines().rev() {
                if line.trim().is_empty() {
                    continue;
                }
                lines.push(line.to_string());
                if lines.len() >= limit {
                    break;
                }
            }
        }
        Ok(lines)
    }

    /// Returns the complete retained history in oldest-to-newest order (capped at 32 MiB).
    pub fn read_all(&self) -> io::Result<String> {
        const MAX_EXPORT_BYTES: u64 = 32 * 1024 * 1024;
        let _state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        let mut paths: Vec<PathBuf> = self
            .sorted_archives_oldest_first()?
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        paths.push(self.path.clone());

        let mut chunks = Vec::new();
        let mut remaining = MAX_EXPORT_BYTES;
        for path in paths.into_iter().rev() {
            if remaining == 0 {
                break;
            }
            let bytes = match read_tail_bytes(&path, remaining) {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err),
            };
            remaining = remaining.saturating_sub(bytes.len() as u64);
            chunks.push(String::from_utf8_lossy(&bytes).into_owned());
        }
        Ok(chunks.into_iter().rev().collect())
    }

    pub fn clear(&self) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.file.take();
        remove_if_exists(&self.path)?;
        for (path, _) in self.archive_files()? {
            remove_if_exists(&path)?;
        }
        let file = open_append(&self.path)?;
        apply_owner(&file, self.owner_uid);
        state.file = Some(file);
        state.day = today_string();
        Ok(())
    }

    pub fn reconfigure(&self, policy: LogPolicy) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.retention_days = policy.normalized().retention_days;
        self.prune_locked(&mut state, SystemTime::now())
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Enforce permissions even when the log file already existed.
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    }
    Ok(file)
}

fn apply_owner(file: &File, owner_uid: Option<u32>) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        use std::os::unix::io::AsRawFd;
        let Some(uid) = owner_uid else {
            return;
        };
        if file
            .metadata()
            .map(|meta| meta.uid() == uid)
            .unwrap_or(false)
        {
            return;
        }
        let rc = unsafe { libc::fchown(file.as_raw_fd(), uid, !0u32 as libc::gid_t) };
        if rc != 0 {
            eprintln!(
                "[vanta] 设置日志文件所有者失败: {}",
                io::Error::last_os_error()
            );
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (file, owner_uid);
    }
}

fn read_tail_bytes(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max_bytes);
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut buf = Vec::with_capacity(len.saturating_sub(start) as usize);
    file.read_to_end(&mut buf)?;
    // Drop a partial leading line when we started mid-file.
    if start > 0 {
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            buf.drain(..=pos);
        }
    }
    Ok(buf)
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn modified_time(meta: &fs::Metadata) -> SystemTime {
    meta.modified().unwrap_or(UNIX_EPOCH)
}

fn file_day(file: &File) -> Option<String> {
    file.metadata()
        .ok()?
        .modified()
        .ok()
        .map(|time| DateTime::<Local>::from(time).format("%Y-%m-%d").to_string())
}

fn today_string() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// Persistent Mihomo runtime log storage.
///
/// Records are stored as JSON Lines so loading the recent view does not
/// depend on parsing arbitrary log payloads. The log directory lives next to
/// the other app data files and follows the same daily rotation policy.
pub struct LogStore {
    rotating: Option<Arc<RotatingFile>>,
    crash_log: Option<PathBuf>,
}

impl LogStore {
    pub fn new(app_root: &Path, policy: LogPolicy) -> Self {
        let path = app_root.join("logs").join("mihomo.log");
        let crash_log = Some(app_root.join("crash.log"));
        match RotatingFile::new(path, policy) {
            Ok(rotating) => Self {
                rotating: Some(Arc::new(rotating)),
                crash_log,
            },
            Err(err) => {
                eprintln!("[vanta] 初始化日志存储失败: {err}");
                Self {
                    rotating: None,
                    crash_log,
                }
            }
        }
    }

    #[cfg(test)]
    fn with_policy(app_root: &Path, policy: LogPolicy) -> io::Result<Self> {
        let path = app_root.join("logs").join("mihomo.log");
        Ok(Self {
            rotating: Some(Arc::new(RotatingFile::new(path, policy)?)),
            crash_log: Some(app_root.join("crash.log")),
        })
    }

    pub fn reconfigure(&self, policy: LogPolicy) {
        let Some(rotating) = self.rotating.as_deref() else {
            return;
        };
        if let Err(err) = rotating.reconfigure(policy) {
            eprintln!("[vanta] 更新日志轮转配置失败: {err}");
        }
    }

    pub fn record(&self, level: &str, source: &str, message: &str) {
        let Some(rotating) = self.rotating.as_deref() else {
            return;
        };
        let record = LogRecord {
            timestamp: Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
            level: normalize_level(level).to_string(),
            source: sanitize_source(source),
            message: sanitize_message(message),
        };
        match serde_json::to_string(&record) {
            Ok(line) => {
                if let Err(err) = rotating.append_line(&line) {
                    eprintln!("[vanta] 写入日志失败: {err}");
                }
            }
            Err(err) => eprintln!("[vanta] 序列化日志失败: {err}"),
        }
    }

    /// Returns the newest `limit` records in oldest-to-newest order.
    pub fn recent(&self, limit: usize) -> Vec<LogRecord> {
        let Some(rotating) = self.rotating.as_deref() else {
            return Vec::new();
        };
        let lines = match rotating.read_last_lines(limit) {
            Ok(lines) => lines,
            Err(err) => {
                eprintln!("[vanta] 读取日志失败: {err}");
                return Vec::new();
            }
        };
        let mut records: Vec<LogRecord> = lines
            .into_iter()
            .filter_map(|line| serde_json::from_str::<LogRecord>(&line).ok())
            .collect();
        records.reverse();
        records
    }

    pub fn export(&self) -> Result<LogExport, String> {
        let rotating = self
            .rotating
            .as_deref()
            .ok_or_else(|| t!("core.logging.logStorageUninitialized"))?;
        let raw = rotating
            .read_all()
            .map_err(|err| t!("core.logging.readLogFileFailed", err = err))?;
        let records: Vec<LogRecord> = raw
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str::<LogRecord>(line).ok())
            .collect();
        let exported_at = Local::now();
        let mut content = t!(
            "core.logging.logExportHeader",
            arg0 = exported_at.format("%Y-%m-%d %H:%M:%S %:z"),
            arg1 = records.len()
        );
        for record in &records {
            content.push_str(&format!(
                "{} [{}] [{}] {}\n",
                record.timestamp,
                record.level.to_ascii_uppercase(),
                record.source,
                record.message
            ));
        }
        if let Some(crash_path) = self.crash_log.as_deref() {
            if let Some(crash) = crate::core::crash::read_crash_log(crash_path) {
                content.push_str(&crash);
                content.push('\n');
            }
        }
        Ok(LogExport {
            filename: format!("vanta-logs-{}.log", exported_at.format("%Y%m%d-%H%M%S")),
            content,
            count: records.len(),
        })
    }

    pub fn clear(&self) -> Result<(), String> {
        let rotating = self
            .rotating
            .as_deref()
            .ok_or_else(|| t!("core.logging.logStorageUninitialized"))?;
        rotating
            .clear()
            .map_err(|err| t!("core.logging.clearLogsFailed", err = err))?;
        if let Some(crash_path) = self.crash_log.as_deref() {
            let _ = fs::remove_file(crash_path);
        }
        Ok(())
    }
}

/// Infer a coarse level for a raw Mihomo line. The log page uses the same
/// heuristic so persisted and live entries stay consistent.
pub fn level_for_mihomo_line(line: &str) -> &'static str {
    let lower = line.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("fatal") || lower.contains("[stderr]") {
        "error"
    } else if lower.contains("warn") {
        "warning"
    } else if lower.contains("debug") {
        "debug"
    } else {
        "info"
    }
}

fn normalize_level(level: &str) -> &'static str {
    match level.to_ascii_lowercase().as_str() {
        "debug" => "debug",
        "warning" | "warn" => "warning",
        "error" | "fatal" => "error",
        _ => "info",
    }
}

fn sanitize_source(source: &str) -> String {
    let source = source.trim();
    if source.is_empty() {
        "app".to_string()
    } else {
        source.chars().take(32).collect()
    }
}

pub fn redact_sensitive(raw: &str) -> String {
    static URL_RE: OnceLock<regex::Regex> = OnceLock::new();
    static SECRET_RE: OnceLock<regex::Regex> = OnceLock::new();
    let url_re = URL_RE.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)\b(https?|socks5h?|ss|ssr|vmess|vless|trojan|hysteria2?|hy2|tuic)://[^\s]+"#,
        )
        .expect("valid url redaction regex")
    });
    let secret_re = SECRET_RE.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)\b(secret|token|password|passwd|authorization|apikey|api_key)\s*([=:])\s*[^\s,;]+"#,
        )
        .expect("valid secret redaction regex")
    });
    let urls = url_re.replace_all(raw, "${1}://***");
    secret_re.replace_all(&urls, "${1}${2}***").into_owned()
}

fn sanitize_message(raw: &str) -> String {
    let redacted = redact_sensitive(raw);
    let flat = redacted.replace(['\r', '\n'], " ");
    if flat.len() <= MAX_MESSAGE_BYTES {
        return flat;
    }
    let marker = " … [truncated]";
    let budget = MAX_MESSAGE_BYTES.saturating_sub(marker.len());
    let mut end = budget.min(flat.len());
    while end > 0 && !flat.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &flat[..end], marker)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use uuid::Uuid;

    fn temp_root() -> PathBuf {
        std::env::temp_dir().join(format!("vanta-log-test-{}", Uuid::new_v4()))
    }

    #[cfg(unix)]
    #[test]
    fn owner_is_preserved_across_rotation() {
        use std::os::unix::fs::MetadataExt;
        let root = temp_root();
        let file = root.join("logs").join("mihomo.log");
        let uid = unsafe { libc::geteuid() };
        let rotating =
            RotatingFile::with_owner(file.clone(), LogPolicy::from_days(7), Some(uid)).unwrap();
        let first = Local
            .with_ymd_and_hms(2026, 12, 15, 23, 59, 59)
            .single()
            .unwrap();
        rotating.append_line_at("day-one", first).unwrap();
        let second = first + chrono::Duration::seconds(5);
        rotating.append_line_at("day-two", second).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().uid(), uid);
        let archive = rotating.archive_files().unwrap().remove(0).0;
        assert_eq!(fs::metadata(archive).unwrap().uid(), uid);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_day_change_rotates_once() {
        let root = temp_root();
        let file = root.join("logs").join("mihomo.log");
        let rotating = RotatingFile::new(file, LogPolicy::from_days(7)).unwrap();
        let first = Local
            .with_ymd_and_hms(2026, 12, 15, 23, 59, 59)
            .single()
            .unwrap();
        rotating.append_line_at("day-one-a", first).unwrap();
        rotating.append_line_at("day-one-b", first).unwrap();
        assert!(rotating.archive_files().unwrap().is_empty());

        let second = first + chrono::Duration::seconds(2);
        rotating.append_line_at("day-two", second).unwrap();
        assert_eq!(rotating.archive_files().unwrap().len(), 1);

        rotating
            .append_line_at("day-two-b", second + chrono::Duration::seconds(10))
            .unwrap();
        assert_eq!(rotating.archive_files().unwrap().len(), 1);

        let all = rotating.read_all().unwrap();
        assert!(all.find("day-one-a").unwrap() < all.find("day-two").unwrap());
        let lines = rotating.read_last_lines(3).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "day-two-b");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn large_same_day_file_is_not_split_by_size() {
        let root = temp_root();
        let file = root.join("logs").join("mihomo.log");
        let rotating = RotatingFile::new(file.clone(), LogPolicy::from_days(7)).unwrap();
        let first = Local
            .with_ymd_and_hms(2026, 12, 15, 9, 0, 0)
            .single()
            .unwrap();
        for index in 0..200 {
            rotating
                .append_line_at(&format!("line-{index:03} {}", "x".repeat(200)), first)
                .unwrap();
        }
        assert!(fs::metadata(&file).unwrap().len() > 40_000);
        assert!(rotating.archive_files().unwrap().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn archives_older_than_retention_are_deleted() {
        let root = temp_root();
        let file = root.join("logs").join("mihomo.log");
        let rotating = RotatingFile::new(file, LogPolicy::from_days(2)).unwrap();
        let now = Local::now();
        rotating.append_line_at("old-day", now).unwrap();
        rotating
            .append_line_at("next-day", now + chrono::Duration::days(1))
            .unwrap();
        let old_archive = rotating.archive_files().unwrap().remove(0).0;

        let old_file = OpenOptions::new().write(true).open(&old_archive).unwrap();
        old_file
            .set_modified(SystemTime::now() - Duration::from_secs(4 * 24 * 60 * 60))
            .unwrap();
        rotating
            .append_line_at("third-day", now + chrono::Duration::days(2))
            .unwrap();
        assert!(!old_archive.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn sanitize_message_redacts_urls_and_secrets() {
        let redacted = sanitize_message(
            "import https://user:pass@example.com/sub?token=abc&flag=1 secret=s3cr3t",
        );
        assert!(!redacted.contains("user:pass"));
        assert!(!redacted.contains("token=abc"));
        assert!(!redacted.contains("s3cr3t"));
        assert!(redacted.contains("https://***"));
    }

    #[test]
    fn log_store_reloads_recent_records_and_exports_all_retained_records() {
        let root = temp_root();
        let log_policy = LogPolicy::from_days(7);
        let store = LogStore::with_policy(&root, log_policy).unwrap();
        for index in 0..12 {
            store.record(
                if index % 2 == 0 { "info" } else { "warning" },
                "mihomo",
                &format!("record-{index:02}"),
            );
        }

        let reloaded = LogStore::with_policy(&root, log_policy).unwrap();
        let recent = reloaded.recent(5);
        assert_eq!(recent.len(), 5);
        assert_eq!(recent.last().unwrap().message, "record-11");
        assert_eq!(recent.last().unwrap().level, "warning");

        let exported = reloaded.export().unwrap();
        assert_eq!(exported.count, 12);
        assert!(exported.content.contains("record-11"));
        assert!(exported.content.contains("record-00"));
        assert!(exported.filename.starts_with("vanta-logs-"));

        reloaded.clear().unwrap();
        assert!(reloaded.recent(10).is_empty());
        assert_eq!(reloaded.export().unwrap().count, 0);
        let _ = fs::remove_dir_all(root);
    }
}
