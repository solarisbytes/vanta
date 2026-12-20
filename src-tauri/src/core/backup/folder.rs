use crate::core::backup::config::validate_folder_path;
use crate::core::backup::{is_safe_file_name, BackupStore};
use crate::t;
use async_trait::async_trait;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::time::Duration;
use uuid::Uuid;

/// Local or sync-folder backend (iCloud Drive, OneDrive, Dropbox, …).
pub struct FolderStore {
    root: PathBuf,
}

impl FolderStore {
    pub fn new(path: &str, app_data_dir: &Path) -> Result<Self, String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(t!("backup.folder.saveBackupFolderFirst"));
        }
        validate_folder_path(trimmed, app_data_dir)?;
        Ok(Self {
            root: PathBuf::from(trimmed),
        })
    }

    fn placeholder_name(name: &str) -> String {
        format!(".{name}.icloud")
    }

    fn ensure_safe_target(root: &Path, target: &Path) -> Result<PathBuf, String> {
        let canonical_root = fs::canonicalize(root)
            .map_err(|e| t!("backup.folder.backupFolderUnavailable", e = e))?;
        let canonical_target = fs::canonicalize(target).map_err(|_| {
            t!(
                "backup.folder.backupFileNotFoundPath",
                arg0 = target.display()
            )
        })?;
        if !canonical_target.starts_with(&canonical_root) {
            return Err(t!("backup.folder.backupPathEscapesFolder"));
        }
        Ok(canonical_target)
    }

    fn remove_safe_file(canonical_root: &Path, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Ok(());
        }
        if let Ok(canonical) = fs::canonicalize(path) {
            if !canonical.starts_with(canonical_root) {
                return Err(t!("backup.folder.backupPathEscapesFolder"));
            }
        }
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(t!("backup.folder.deleteOldBackupsFailed", err = err)),
        }
    }
}

#[async_trait]
impl BackupStore for FolderStore {
    async fn probe(&self) -> Result<(), String> {
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            fs::create_dir_all(&root)
                .map_err(|e| t!("backup.folder.createBackupFolderFailed", e = e))?;
            let canonical_root = fs::canonicalize(&root)
                .map_err(|e| t!("backup.folder.backupFolderUnavailable", e = e))?;
            let probe = canonical_root.join(format!(".{}.probe", Uuid::new_v4().simple()));
            let result = (|| -> Result<(), String> {
                fs::write(&probe, b"vanta-backup-probe")
                    .map_err(|e| t!("backup.folder.backupFolderNotWritable", e = e))?;
                let content = fs::read(&probe)
                    .map_err(|e| t!("backup.folder.backupFolderNotReadable", e = e))?;
                if content != b"vanta-backup-probe" {
                    return Err(t!("backup.folder.backupFolderReadWriteCheckFailed"));
                }
                Ok(())
            })();
            let _ = fs::remove_file(&probe);
            result
        })
        .await
        .map_err(|e| t!("backup.folder.backupFolderCheckFailed", e = e))?
    }

    async fn list(&self) -> Result<Vec<String>, String> {
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
            if !root.exists() {
                return Ok(Vec::new());
            }
            let entries = fs::read_dir(&root)
                .map_err(|e| t!("backup.folder.readBackupFolderFailed", e = e))?;
            let mut names = BTreeSet::new();
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(_) => continue,
                };
                let file_type = match entry.file_type() {
                    Ok(file_type) => file_type,
                    Err(_) => continue,
                };
                if !file_type.is_file() {
                    continue;
                }
                let raw = entry.file_name();
                let Some(raw) = raw.to_str() else {
                    continue;
                };
                if let Some(inner) = raw
                    .strip_prefix('.')
                    .and_then(|rest| rest.strip_suffix(".icloud"))
                {
                    if is_safe_file_name(inner) {
                        names.insert(inner.to_string());
                    }
                    continue;
                }
                if raw.starts_with('.') {
                    // Temp files (`.name.part`), `.DS_Store`, probe files, …
                    continue;
                }
                if is_safe_file_name(raw) {
                    names.insert(raw.to_string());
                }
            }
            Ok(names.into_iter().collect())
        })
        .await
        .map_err(|e| t!("backup.folder.readBackupFolderFailed", e = e))?
    }

    async fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let root = self.root.clone();
        let name = name.to_string();
        let bytes = bytes.to_vec();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            fs::create_dir_all(&root)
                .map_err(|e| t!("backup.folder.createBackupFolderFailed", e = e))?;
            let canonical_root = fs::canonicalize(&root)
                .map_err(|e| t!("backup.folder.backupFolderUnavailable", e = e))?;
            let target = canonical_root.join(&name);
            let temp =
                canonical_root.join(format!(".{name}.{}.part", uuid::Uuid::new_v4().simple()));
            let result = (|| -> Result<(), String> {
                let mut file = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&temp)
                    .map_err(|e| t!("backup.folder.writeTempBackupFailed", e = e))?;
                file.write_all(&bytes)
                    .map_err(|e| t!("backup.folder.writeTempBackupFailed", e = e))?;
                file.sync_all()
                    .map_err(|e| t!("backup.folder.flushTempBackupFailed", e = e))?;
                drop(file);
                #[cfg(target_os = "windows")]
                if target.exists() {
                    // Windows `rename` refuses to overwrite an existing target.
                    fs::remove_file(&target)
                        .map_err(|e| t!("backup.folder.replaceBackupFileFailed", e = e))?;
                }
                fs::rename(&temp, &target)
                    .map_err(|e| t!("backup.folder.replaceBackupFileFailed", e = e))?;
                Ok(())
            })();
            if result.is_err() {
                let _ = fs::remove_file(&temp);
            }
            result
        })
        .await
        .map_err(|e| t!("backup.folder.writeBackupFileFailed", e = e))?
    }

    async fn get(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let root = self.root.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
            if !root.exists() {
                return Err(t!("backup.folder.backupFileNotFoundName", name = name));
            }
            let target = root.join(&name);
            let placeholder = root.join(Self::placeholder_name(&name));
            #[cfg(target_os = "macos")]
            {
                if (!target.exists() && placeholder.exists())
                    || (target.exists() && icloud_status_incomplete(&target))
                {
                    ensure_icloud_downloaded(&target)?;
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = &placeholder;
            if !target.exists() {
                return Err(t!("backup.folder.backupFileNotFoundName", name = name));
            }
            let canonical = Self::ensure_safe_target(&root, &target)?;
            let metadata = fs::metadata(&canonical)
                .map_err(|e| t!("backup.folder.readBackupMetadataFailed", e = e))?;
            if metadata.len() > max_bytes as u64 {
                return Err(t!("backup.folder.backupFileTooLarge"));
            }
            let mut file = File::open(&canonical)
                .map_err(|e| t!("backup.folder.openBackupFileFailed", e = e))?;
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let read = file
                    .read(&mut buffer)
                    .map_err(|e| t!("backup.folder.readBackupFileFailed", e = e))?;
                if read == 0 {
                    break;
                }
                if bytes.len().saturating_add(read) > max_bytes {
                    return Err(t!("backup.folder.backupFileTooLarge"));
                }
                bytes.extend_from_slice(&buffer[..read]);
            }
            Ok(bytes)
        })
        .await
        .map_err(|e| t!("backup.folder.readBackupFileFailed", e = e))?
    }

    async fn delete(&self, name: &str) -> Result<(), String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let root = self.root.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            if !root.exists() {
                return Ok(());
            }
            let canonical_root = match fs::canonicalize(&root) {
                Ok(path) => path,
                Err(_) => return Ok(()),
            };
            let target = canonical_root.join(&name);
            let placeholder = canonical_root.join(Self::placeholder_name(&name));
            Self::remove_safe_file(&canonical_root, &target)?;
            Self::remove_safe_file(&canonical_root, &placeholder)?;
            Ok(())
        })
        .await
        .map_err(|e| t!("backup.folder.deleteOldBackupsError", e = e))?
    }
}

#[cfg(target_os = "macos")]
fn icloud_status_incomplete(target: &Path) -> bool {
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::AnyObject;
    use objc2_foundation::{
        NSFileManager, NSString, NSURLUbiquitousItemDownloadingStatusCurrent,
        NSURLUbiquitousItemDownloadingStatusKey, NSURL,
    };
    let path = target.to_string_lossy().into_owned();
    autoreleasepool(|_| unsafe {
        let fm = NSFileManager::defaultManager();
        let ns_path = NSString::from_str(&path);
        let url = NSURL::fileURLWithPath(&ns_path);
        if !fm.isUbiquitousItemAtURL(&url) {
            return false;
        }
        let mut value: Option<Retained<AnyObject>> = None;
        if url
            .getResourceValue_forKey_error(&mut value, NSURLUbiquitousItemDownloadingStatusKey)
            .is_err()
        {
            return false;
        }
        let current = NSURLUbiquitousItemDownloadingStatusCurrent.to_string();
        match value
            .as_deref()
            .and_then(|value| value.downcast_ref::<NSString>())
        {
            Some(status) => status.to_string() != current,
            None => false,
        }
    })
}

#[cfg(target_os = "macos")]
fn ensure_icloud_downloaded(target: &Path) -> Result<(), String> {
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::AnyObject;
    use objc2_foundation::{
        NSFileManager, NSString, NSURLUbiquitousItemDownloadingStatusCurrent,
        NSURLUbiquitousItemDownloadingStatusKey, NSURL,
    };
    let path = target.to_string_lossy().into_owned();
    let current = autoreleasepool(|_| unsafe {
        let fm = NSFileManager::defaultManager();
        let ns_path = NSString::from_str(&path);
        let url = NSURL::fileURLWithPath(&ns_path);
        if let Err(err) = fm.startDownloadingUbiquitousItemAtURL_error(&url) {
            return Err(t!(
                "backup.folder.startIcloudDownloadFailed",
                arg0 = err.localizedDescription()
            ));
        }
        Ok(NSURLUbiquitousItemDownloadingStatusCurrent.to_string())
    })?;
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        if target.exists() {
            let ready = autoreleasepool(|_| unsafe {
                let ns_path = NSString::from_str(&path);
                let url = NSURL::fileURLWithPath(&ns_path);
                url.removeCachedResourceValueForKey(NSURLUbiquitousItemDownloadingStatusKey);
                let mut value: Option<Retained<AnyObject>> = None;
                let status_ok = url
                    .getResourceValue_forKey_error(
                        &mut value,
                        NSURLUbiquitousItemDownloadingStatusKey,
                    )
                    .is_ok();
                let status = value
                    .as_deref()
                    .and_then(|value| value.downcast_ref::<NSString>())
                    .map(|status| status.to_string());
                !status_ok || status.as_deref() == Some(current.as_str())
            });
            if ready {
                return Ok(());
            }
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(t!("backup.folder.icloudFileNotDownloaded"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(label: &str) -> (FolderStore, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "vanta-folder-store-test-{label}-{}",
            Uuid::new_v4().simple()
        ));
        let app_data = base.join("app-data");
        let root = base.join("backup");
        fs::create_dir_all(&app_data).unwrap();
        let store = FolderStore::new(&root.to_string_lossy(), &app_data).unwrap();
        (store, root, base)
    }

    #[tokio::test]
    async fn put_list_get_delete_roundtrip() {
        let (store, root, base) = temp_store("roundtrip");
        assert!(store.list().await.unwrap().is_empty());
        store.probe().await.unwrap();
        assert!(root.exists());

        let name = "vanta-backup_abc_20260101T000000Z_rev1.json";
        store.put(name, b"hello").await.unwrap();
        assert_eq!(store.list().await.unwrap(), vec![name.to_string()]);
        assert_eq!(store.get(name, 1024).await.unwrap(), b"hello");
        assert!(store.get(name, 4).await.unwrap_err().contains("大小上限"));
        store.delete(name).await.unwrap();
        store.delete(name).await.unwrap();
        assert!(store.list().await.unwrap().is_empty());
        assert!(store.get(name, 1024).await.is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[tokio::test]
    async fn list_resolves_icloud_placeholders_and_filters_temp_files() {
        let (store, root, base) = temp_store("placeholders");
        fs::create_dir_all(&root).unwrap();
        let name = "vanta-backup_abc_20260101T000000Z_rev1.json";
        let other = "vanta-backup_abc_20260102T000000Z_rev1.json";
        fs::write(root.join(name), b"localized").unwrap();
        fs::write(root.join(format!(".{name}.icloud")), b"placeholder").unwrap();
        fs::write(root.join(format!(".{other}.icloud")), b"placeholder").unwrap();
        fs::write(root.join(".hidden.part"), b"temp").unwrap();
        fs::write(root.join(".DS_Store"), b"junk").unwrap();
        fs::write(root.join("name 2.json"), b"conflict").unwrap();
        fs::write(root.join("name (conflicted copy).json"), b"conflict").unwrap();

        let mut names = store.list().await.unwrap();
        names.sort();
        assert_eq!(
            names,
            vec![name.to_string(), other.to_string()],
            "placeholders resolved and deduped, temp/conflict files filtered"
        );

        // Deleting the localized file also removes the stale placeholder.
        store.delete(name).await.unwrap();
        assert!(!root.join(name).exists());
        assert!(!root.join(format!(".{name}.icloud")).exists());

        // Placeholder-only entry is deleted too.
        store.delete(other).await.unwrap();
        assert!(!root.join(format!(".{other}.icloud")).exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn rejects_unsafe_paths_without_creating_directories() {
        let base = std::env::temp_dir().join(format!(
            "vanta-folder-store-test-paths-{}",
            Uuid::new_v4().simple()
        ));
        let app_data = base.join("app-data");
        fs::create_dir_all(&app_data).unwrap();
        assert!(FolderStore::new("relative/path", &app_data).is_err());
        assert!(FolderStore::new("/tmp/../etc", &app_data).is_err());
        let inside = app_data.join("backups");
        assert!(FolderStore::new(&inside.to_string_lossy(), &app_data).is_err());
        assert!(!inside.exists());
        let _ = fs::remove_dir_all(base);
    }
}
