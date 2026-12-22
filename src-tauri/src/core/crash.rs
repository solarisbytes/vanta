use chrono::Local;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static CRASH_LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

const MAX_CRASH_LINE_BYTES: usize = 8 * 1024;

pub fn format_panic_line(payload: &str, location: Option<&str>) -> String {
    let redacted = crate::core::logging::redact_sensitive(payload);
    let flat = redacted.replace(['\r', '\n'], " ");
    let mut line = format!(
        "{} [panic] {}",
        Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
        match location {
            Some(loc) if !loc.is_empty() => format!("{loc}: {flat}"),
            _ => flat,
        }
    );
    if line.len() > MAX_CRASH_LINE_BYTES {
        let mut end = MAX_CRASH_LINE_BYTES;
        while end > 0 && !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
    }
    line
}

pub fn append_crash_line(path: &Path, line: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        let _ = writeln!(file, "{line}");
        let _ = file.sync_all();
    }
}

pub fn install_panic_hook(path: PathBuf) {
    let _ = CRASH_LOG_PATH.set(path);
    std::panic::set_hook(Box::new(|info| {
        let payload = if let Some(message) = info.payload().downcast_ref::<&str>() {
            (*message).to_string()
        } else if let Some(message) = info.payload().downcast_ref::<String>() {
            message.clone()
        } else {
            "non-string panic payload".to_string()
        };
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
        let line = format_panic_line(&payload, location.as_deref());
        if let Some(path) = CRASH_LOG_PATH.get() {
            append_crash_line(path, &line);
        }
        eprintln!("[vanta] {line}");
    }));
}

pub fn read_crash_log(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|content| content.trim().to_string())
        .filter(|content| !content.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_line_redacts_urls_and_credentials() {
        let line = format_panic_line(
            "failed https://user:pass@example.com/sub?token=abc secret=xyz",
            Some("src/lib.rs:10:5"),
        );
        assert!(line.contains("src/lib.rs:10:5"));
        assert!(!line.contains("user:pass"));
        assert!(!line.contains("token=abc"));
        assert!(!line.contains("secret=xyz"));
    }

    #[test]
    fn panic_line_is_truncated_and_flattened() {
        let payload = format!("line1\nline2{}", "x".repeat(20_000));
        let line = format_panic_line(&payload, None);
        assert!(!line.contains('\n'));
        assert!(line.len() <= MAX_CRASH_LINE_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn crash_log_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "vanta-crash-perm-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let path = dir.join("crash.log");
        append_crash_line(&path, "line");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn crash_line_appends_to_file() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-crash-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let path = dir.join("crash.log");
        append_crash_line(&path, "first");
        append_crash_line(&path, "second");
        let content = read_crash_log(&path).unwrap();
        assert!(content.contains("first"));
        assert!(content.contains("second"));
    }
}
