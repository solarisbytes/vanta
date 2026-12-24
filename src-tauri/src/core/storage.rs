use crate::t;
use chrono::Utc;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Result of loading a persisted JSON file.
/// Distinguishes missing files from corrupted files so callers never silently reset credentials.
#[derive(Debug)]
pub enum LoadOutcome<T> {
    Ok(T),
    Missing,
    Recovered {
        value: T,
        err: String,
    },
    Corrupt {
        err: String,
        quarantined: Option<PathBuf>,
    },
}

/// Atomic JSON file primitive with `.bak` rotation, corruption quarantine, and optional `0600` permissions.
#[derive(Debug, Clone)]
pub struct JsonFile {
    path: PathBuf,
    bak: PathBuf,
    restrict_permissions: bool,
}

impl JsonFile {
    /// Standard JSON file (e.g., overrides, profiles index, ui-state).
    pub fn standard(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let bak = backup_path(&path);
        Self {
            path,
            bak,
            restrict_permissions: false,
        }
    }

    /// Secret-bearing JSON file (e.g., `settings.json` with `controllerSecret`): enforced `0600` on Unix.
    pub fn secret(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let bak = backup_path(&path);
        Self {
            path,
            bak,
            restrict_permissions: true,
        }
    }

    pub fn load<T: DeserializeOwned>(&self) -> LoadOutcome<T> {
        let primary_exists = self.path.exists();

        if primary_exists {
            match read_json::<T>(&self.path) {
                Ok(val) => return LoadOutcome::Ok(val),
                Err(primary_err) => {
                    let quarantined = quarantine_file(&self.path);
                    if self.bak.exists() {
                        if let Ok(recovered) = read_json::<T>(&self.bak) {
                            // Restore main file from healthy backup when possible.
                            let _ = copy_atomic(&self.bak, &self.path, self.restrict_permissions);
                            return LoadOutcome::Recovered {
                                value: recovered,
                                err: primary_err,
                            };
                        }
                    }
                    return LoadOutcome::Corrupt {
                        err: primary_err,
                        quarantined,
                    };
                }
            }
        }

        // Primary file missing: check if a backup exists (e.g. interrupted manual edit).
        if self.bak.exists() {
            match read_json::<T>(&self.bak) {
                Ok(recovered) => {
                    let _ = copy_atomic(&self.bak, &self.path, self.restrict_permissions);
                    return LoadOutcome::Recovered {
                        value: recovered,
                        err: t!("core.profile.mainConfigRestoredFromBak"),
                    };
                }
                Err(bak_err) => {
                    return LoadOutcome::Corrupt {
                        err: t!(
                            "core.storage.mainConfigMissingBackupCorrupt",
                            bak_err = bak_err
                        ),
                        quarantined: None,
                    };
                }
            }
        }

        LoadOutcome::Missing
    }

    pub fn save<T: Serialize + ?Sized>(&self, value: &T) -> Result<(), String> {
        let json = serde_json::to_string_pretty(value).map_err(|e| {
            t!(
                "core.storage.serializeFailed",
                arg0 = display_name(&self.path),
                e = e
            )
        })?;
        self.save_raw(&json)
    }

    pub fn save_raw(&self, content: &str) -> Result<(), String> {
        // Rotate existing primary file to `.bak` atomically only when it is valid JSON,
        // so a corrupt primary file can never overwrite a healthy backup.
        if self.path.exists() {
            let should_rotate = fs::read_to_string(&self.path).ok().is_some_and(|existing| {
                serde_json::from_str::<serde_json::Value>(&existing).is_ok()
            });
            if should_rotate {
                let _ = copy_atomic(&self.path, &self.bak, self.restrict_permissions);
            }
        }
        atomic_write_text(&self.path, content, self.restrict_permissions)
    }

    /// Mirror the current primary file into `.bak`.
    ///
    /// Used after saving when a previously stored secret was removed from the
    /// payload, so the rotated backup does not keep the old secret around.
    pub fn refresh_backup(&self) {
        if self.path.exists() {
            let _ = copy_atomic(&self.path, &self.bak, self.restrict_permissions);
        }
    }
}

fn resolve_write_target(path: &Path) -> Result<PathBuf, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(path).map_err(|err| {
            t!(
                "core.storage.readFailed",
                arg0 = path.display().to_string(),
                e = err
            )
        }),
        _ => Ok(path.to_path_buf()),
    }
}

/// Atomically write UTF-8 text via a sibling temporary file + `sync_all` + `rename`.
pub fn atomic_write_text(
    path: &Path,
    content: &str,
    restrict_permissions: bool,
) -> Result<(), String> {
    let resolved = resolve_write_target(path)?;
    let path = resolved.as_path();
    let existing_permissions = if restrict_permissions {
        None
    } else {
        fs::metadata(path).ok().map(|meta| meta.permissions())
    };
    let parent = path
        .parent()
        .ok_or_else(|| t!("core.storage.invalidFilePath", arg0 = path.display()))?;
    fs::create_dir_all(parent).map_err(|e| {
        t!(
            "core.storage.createDirFailed",
            arg0 = parent.display(),
            e = e
        )
    })?;

    let tmp_name = format!(
        ".{}.tmp.{}.{}",
        display_name(path),
        std::process::id(),
        Uuid::new_v4().simple()
    );
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> Result<(), String> {
        let mut file = create_temp_file(&tmp_path, restrict_permissions)
            .map_err(|e| t!("core.storage.createTempFileFailed", e = e))?;
        if let Some(permissions) = existing_permissions.clone() {
            file.set_permissions(permissions)
                .map_err(|e| t!("core.storage.writeTempFileFailed", e = e))?;
        }
        file.write_all(content.as_bytes())
            .map_err(|e| t!("core.storage.writeTempFileFailed", e = e))?;
        file.sync_all()
            .map_err(|e| t!("core.storage.flushDiskCacheFailed", e = e))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(t!(
            "core.storage.atomicReplaceFailed",
            arg0 = display_name(path),
            err = err
        ));
    }

    Ok(())
}

fn create_temp_file(path: &Path, restrict_permissions: bool) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);

    #[cfg(not(unix))]
    let _ = restrict_permissions;

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if restrict_permissions {
            opts.mode(0o600);
        }
    }

    let file = opts.open(path)?;

    #[cfg(unix)]
    if restrict_permissions {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    }

    Ok(file)
}

fn copy_atomic(src: &Path, dst: &Path, restrict_permissions: bool) -> Result<(), String> {
    let content =
        fs::read_to_string(src).map_err(|e| t!("core.storage.readSourceFileFailed", e = e))?;
    atomic_write_text(dst, &content, restrict_permissions)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| t!("core.storage.readFailed", arg0 = display_name(path), e = e))?;
    serde_json::from_str::<T>(&raw)
        .map_err(|e| t!("core.storage.parseFailed", arg0 = display_name(path), e = e))
}

fn quarantine_file(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let name = display_name(path);
    let target = parent.join(format!("{name}.corrupt.{}", Utc::now().timestamp_millis()));
    if fs::rename(path, &target).is_ok() || fs::copy(path, &target).is_ok() {
        Some(target)
    } else {
        None
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct Sample {
        secret: String,
        port: u16,
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vanta-storage-test-{label}-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_returns_missing() {
        let dir = temp_dir("missing");
        let jf = JsonFile::secret(dir.join("settings.json"));
        assert!(matches!(jf.load::<Sample>(), LoadOutcome::Missing));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn save_rotates_backup_and_recovers_from_corruption() {
        let dir = temp_dir("recover");
        let path = dir.join("settings.json");
        let jf = JsonFile::secret(&path);

        let v1 = Sample {
            secret: "sec-1".into(),
            port: 7897,
        };
        let v2 = Sample {
            secret: "sec-2".into(),
            port: 7898,
        };
        jf.save(&v1).unwrap();
        jf.save(&v2).unwrap();

        assert!(dir.join("settings.json.bak").exists());
        match jf.load::<Sample>() {
            LoadOutcome::Ok(v) => assert_eq!(v, v2),
            other => panic!("expected Ok(v2), got {other:?}"),
        }

        // Corrupt primary file; load should recover from `.bak` (v1) and quarantine corrupt primary
        fs::write(&path, "{ invalid json").unwrap();
        match jf.load::<Sample>() {
            LoadOutcome::Recovered { value, .. } => assert_eq!(value, v1),
            other => panic!("expected Recovered(v1), got {other:?}"),
        }

        let has_corrupt = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt."));
        assert!(has_corrupt);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn both_corrupt_returns_corrupt_with_quarantine() {
        let dir = temp_dir("both-corrupt");
        let path = dir.join("settings.json");
        fs::write(&path, "not json").unwrap();
        fs::write(dir.join("settings.json.bak"), "also not json").unwrap();

        let jf = JsonFile::secret(&path);
        match jf.load::<Sample>() {
            LoadOutcome::Corrupt { quarantined, .. } => assert!(quarantined.is_some()),
            other => panic!("expected Corrupt, got {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_preserves_existing_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("preserve-perm");
        let path = dir.join("config.json");
        fs::write(&path, "{}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        atomic_write_text(&path, "{\"a\":1}", false).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_follows_symlink_target() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("symlink");
        let target = dir.join("real.json");
        let link = dir.join("link.json");
        fs::write(&target, "old").unwrap();
        symlink(&target, &link).unwrap();
        atomic_write_text(&link, "new", false).unwrap();
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn secret_file_enforces_0600_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("perm");
        let path = dir.join("settings.json");
        let jf = JsonFile::secret(&path);
        jf.save(&Sample {
            secret: "top-secret".into(),
            port: 9097,
        })
        .unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(dir);
    }
}
