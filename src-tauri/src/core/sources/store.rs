use super::diagnostics::{error, owner_set, SourceIssue, REMOTE_SNAPSHOT_MISSING};
use super::{
    is_valid_identifier, is_valid_sha256_hex, is_valid_source_id, snapshot_rel_path, RemoteSet,
    RemoteSource, SnapshotMeta, SourceError, SourceStatus, SourcesFile, MAX_SOURCES,
    MAX_SOURCE_SNAPSHOT_BYTES, MAX_TOTAL_SNAPSHOT_BYTES, SOURCES_VERSION,
};
use crate::core::models::Diagnostic;
use crate::core::paths::AppPaths;
use crate::core::storage::{JsonFile, LoadOutcome};
use chrono::Utc;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub enum SourcesLoadOutcome {
    Ok(SourcesFile),
    Missing,
    #[allow(dead_code)]
    Recovered {
        value: SourcesFile,
        err: String,
    },
    Corrupt {
        err: String,
    },
    UnsupportedVersion(u32),
}

pub fn load_sources_outcome(paths: &AppPaths) -> SourcesLoadOutcome {
    match JsonFile::secret(&paths.sources_file).load::<SourcesFile>() {
        LoadOutcome::Ok(file) => classify(file),
        LoadOutcome::Missing => SourcesLoadOutcome::Missing,
        LoadOutcome::Recovered { value, err } => match classify(value) {
            SourcesLoadOutcome::Ok(file) => SourcesLoadOutcome::Recovered { value: file, err },
            SourcesLoadOutcome::UnsupportedVersion(version) => {
                SourcesLoadOutcome::UnsupportedVersion(version)
            }
            _ => SourcesLoadOutcome::Recovered {
                value: SourcesFile::default(),
                err,
            },
        },
        LoadOutcome::Corrupt { err, .. } => SourcesLoadOutcome::Corrupt { err },
    }
}

fn classify(file: SourcesFile) -> SourcesLoadOutcome {
    if file.version != SOURCES_VERSION {
        SourcesLoadOutcome::UnsupportedVersion(file.version)
    } else {
        SourcesLoadOutcome::Ok(file)
    }
}

pub fn load_sources_for_runtime(paths: &AppPaths) -> SourcesFile {
    match load_sources_outcome(paths) {
        SourcesLoadOutcome::Ok(file) | SourcesLoadOutcome::Recovered { value: file, .. } => {
            sanitize_loaded_sources(paths, file)
        }
        SourcesLoadOutcome::Missing => SourcesFile::default(),
        SourcesLoadOutcome::Corrupt { err } => {
            eprintln!("[vanta] sources.json corrupt, ignoring: {err}");
            SourcesFile::default()
        }
        SourcesLoadOutcome::UnsupportedVersion(version) => {
            eprintln!("[vanta] unsupported sources.json version {version}; leaving file untouched");
            SourcesFile::default()
        }
    }
}

pub fn load_sources_raw(paths: &AppPaths) -> Option<SourcesFile> {
    match load_sources_outcome(paths) {
        SourcesLoadOutcome::Ok(file) | SourcesLoadOutcome::Recovered { value: file, .. } => {
            Some(file)
        }
        _ => None,
    }
}

pub fn save_sources(paths: &AppPaths, file: &SourcesFile) -> Result<(), String> {
    if file.version != SOURCES_VERSION {
        return Err(format!("unsupported sources version {}", file.version));
    }
    if file.sources.len() > MAX_SOURCES {
        return Err(format!("too many remote sources: {}", file.sources.len()));
    }
    JsonFile::secret(&paths.sources_file).save(file)
}

pub fn sanitize_loaded_sources(paths: &AppPaths, mut file: SourcesFile) -> SourcesFile {
    let mut seen_ids = HashSet::new();
    file.sources
        .retain(|source| is_valid_source_id(&source.id) && seen_ids.insert(source.id.clone()));
    file.sources.truncate(MAX_SOURCES);
    for source in &mut file.sources {
        source.sets.retain(|set| is_valid_identifier(&set.id));
        let mut any_enabled_missing = false;
        let mut any_valid = false;
        for set in &source.sets {
            if !set.enabled {
                continue;
            }
            match set.snapshot.as_ref() {
                Some(meta) => match verify_snapshot(paths, &source.id, set, meta) {
                    Ok(()) => any_valid = true,
                    Err(_) => any_enabled_missing = true,
                },
                None => any_enabled_missing = true,
            }
        }
        if any_enabled_missing {
            source.status = SourceStatus::Error;
            source.last_error = Some(SourceError {
                code: REMOTE_SNAPSHOT_MISSING.to_string(),
                message: SourceIssue::new(REMOTE_SNAPSHOT_MISSING, &[("setId", source.id.clone())])
                    .message(),
                at: Utc::now().timestamp_millis(),
            });
        } else if any_valid || source.sets.is_empty() {
            source.status = if source.enabled {
                SourceStatus::Stale
            } else {
                SourceStatus::Idle
            };
            source.last_error = None;
        }
    }
    file
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        use sha2::Digest;
        hasher.update(&buf[..read]);
    }
    use sha2::Digest;
    Ok(hex::encode(hasher.finalize()))
}

fn ensure_no_symlink_components(paths: &AppPaths, path: &Path) -> Result<(), String> {
    let rel = path
        .strip_prefix(&paths.root)
        .map_err(|_| "snapshot path outside app data".to_string())?;
    let mut current = paths.root.clone();
    for component in rel.components() {
        current.push(component);
        if let Ok(meta) = fs::symlink_metadata(&current) {
            if meta.file_type().is_symlink() {
                return Err("snapshot path contains a symlink".to_string());
            }
        }
    }
    Ok(())
}

pub fn verify_snapshot(
    paths: &AppPaths,
    source_id: &str,
    set: &RemoteSet,
    meta: &SnapshotMeta,
) -> Result<(), String> {
    if !is_valid_source_id(source_id)
        || !is_valid_identifier(&set.id)
        || !is_valid_sha256_hex(&meta.sha256)
    {
        return Err("invalid snapshot identifiers".to_string());
    }
    let expected = snapshot_rel_path(source_id, &set.id, &meta.sha256, set.format);
    if meta.path != expected {
        return Err("snapshot path does not match content address".to_string());
    }
    let abs = paths.root.join(&expected);
    ensure_no_symlink_components(paths, &abs)?;
    let link_meta = fs::symlink_metadata(&abs).map_err(|e| format!("snapshot missing: {e}"))?;
    if !link_meta.file_type().is_file() || link_meta.file_type().is_symlink() {
        return Err("snapshot is not a regular file".to_string());
    }
    if link_meta.len() != meta.bytes {
        return Err("snapshot size mismatch".to_string());
    }
    let actual = sha256_file(&abs)?;
    if actual != meta.sha256 {
        return Err("snapshot sha256 mismatch".to_string());
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
pub fn validate_set_snapshot(
    paths: &AppPaths,
    source_id: &str,
    set: &RemoteSet,
) -> Result<(), Diagnostic> {
    let Some(meta) = set.snapshot.as_ref() else {
        return Err(error(
            &SourceIssue::new(REMOTE_SNAPSHOT_MISSING, &[("setId", set.id.clone())]),
            owner_set(source_id, &set.id),
        ));
    };
    verify_snapshot(paths, source_id, set, meta).map_err(|detail| {
        error(
            &SourceIssue::new(
                REMOTE_SNAPSHOT_MISSING,
                &[("setId", set.id.clone()), ("detail", detail)],
            ),
            owner_set(source_id, &set.id),
        )
    })
}

pub fn total_snapshot_bytes(paths: &AppPaths) -> u64 {
    fn walk(dir: &Path, skip: &HashSet<&str>) -> u64 {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        let mut total = 0u64;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if skip.contains(name.as_ref()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                total = total.saturating_add(walk(&entry.path(), skip));
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
        total
    }
    let skip: HashSet<&str> = [".staging", ".trash"].into_iter().collect();
    if !paths.sources_dir.is_dir() {
        return 0;
    }
    walk(&paths.sources_dir, &skip)
}

pub fn source_snapshot_bytes(source: &RemoteSource) -> u64 {
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for set in &source.sets {
        for meta in [set.snapshot.as_ref(), set.previous.as_ref()]
            .into_iter()
            .flatten()
        {
            if seen.insert(meta.sha256.clone()) {
                total = total.saturating_add(meta.bytes);
            }
        }
    }
    total
}

pub fn ensure_budget(paths: &AppPaths, source: &RemoteSource, added: u64) -> Result<(), String> {
    if source_snapshot_bytes(source).saturating_add(added) > MAX_SOURCE_SNAPSHOT_BYTES {
        return Err("source snapshot budget exceeded".to_string());
    }
    if total_snapshot_bytes(paths).saturating_add(added) > MAX_TOTAL_SNAPSHOT_BYTES {
        return Err("global snapshot budget exceeded".to_string());
    }
    Ok(())
}

pub fn commit_staged_files(paths: &AppPaths, staged: &[(PathBuf, String)]) -> Result<(), String> {
    for (src, rel) in staged {
        let dest = paths.root.join(rel);
        ensure_no_symlink_components(paths, &dest)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create snapshot dir failed: {e}"))?;
        }
        if dest.exists() {
            let _ = fs::remove_file(src);
            continue;
        }
        match fs::rename(src, &dest) {
            Ok(()) => {}
            Err(err) => {
                if dest.exists() {
                    let _ = fs::remove_file(&dest);
                    fs::rename(src, &dest).map_err(|e| format!("stage snapshot failed: {e}"))?;
                } else {
                    return Err(format!("stage snapshot failed: {err}"));
                }
            }
        }
    }
    Ok(())
}

pub fn cleanup_source_old_snapshots(paths: &AppPaths, source: &RemoteSource) {
    if !is_valid_source_id(&source.id) {
        return;
    }
    let mut keep = HashSet::new();
    for set in &source.sets {
        for meta in [set.snapshot.as_ref(), set.previous.as_ref()]
            .into_iter()
            .flatten()
        {
            keep.insert(meta.path.clone());
        }
    }
    let dir = paths.sources_dir.join(&source.id);
    if let Ok(sets) = fs::read_dir(&dir) {
        for set_entry in sets.flatten() {
            let set_dir = set_entry.path();
            if !set_dir.is_dir() {
                continue;
            }
            if let Ok(files) = fs::read_dir(&set_dir) {
                for file in files.flatten() {
                    let rel = file
                        .path()
                        .strip_prefix(&paths.root)
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    if !keep.contains(&rel) {
                        let _ = fs::remove_file(file.path());
                    }
                }
            }
            let _ = fs::remove_dir(&set_dir);
        }
    }
    let _ = fs::remove_dir(&dir);
}

pub fn stage_delete_source(paths: &AppPaths, source_id: &str) -> Result<Option<PathBuf>, String> {
    if !is_valid_source_id(source_id) {
        return Err("invalid source id".to_string());
    }
    let dir = paths.sources_dir.join(source_id);
    if !dir.exists() {
        return Ok(None);
    }
    let trash = paths.sources_dir.join(".trash");
    fs::create_dir_all(&trash).map_err(|e| format!("create trash dir failed: {e}"))?;
    let target = trash.join(format!("{source_id}-{}", uuid::Uuid::new_v4().simple()));
    fs::rename(&dir, &target).map_err(|e| format!("stage delete source failed: {e}"))?;
    Ok(Some(target))
}

pub fn restore_staged_delete(
    paths: &AppPaths,
    source_id: &str,
    trash: &Path,
) -> Result<(), String> {
    if !is_valid_source_id(source_id) {
        return Err("invalid source id".to_string());
    }
    let dest = paths.sources_dir.join(source_id);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    fs::rename(trash, &dest).map_err(|e| format!("restore deleted source failed: {e}"))
}

pub fn purge_trash(paths: &AppPaths) {
    let trash = paths.sources_dir.join(".trash");
    if let Ok(entries) = fs::read_dir(&trash) {
        for entry in entries.flatten() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn purge_staging(paths: &AppPaths) {
    let staging = paths.sources_dir.join(".staging");
    if let Ok(entries) = fs::read_dir(&staging) {
        for entry in entries.flatten() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn ensure_source_paths(paths: &AppPaths) -> Result<(), String> {
    fs::create_dir_all(paths.sources_dir.join(".staging"))
        .map_err(|e| format!("create sources dir failed: {e}"))?;
    Ok(())
}
