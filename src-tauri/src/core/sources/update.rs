use super::diagnostics::{
    error, owner_set, owner_source, SourceIssue, REMOTE_FETCH_FAILED, REMOTE_LIMIT_EXCEEDED,
    REMOTE_SHA_MISMATCH, REMOTE_UNBOUND_SLOT,
};
use super::fetch::fetch_url;
use super::manifest::{parse_manifest, ManifestSet, ParsedManifest};
use super::parse::validate_set_content;
use super::store::{ensure_budget, ensure_source_paths, verify_snapshot};
use super::{
    new_source_id, redact_url, sha256_hex, snapshot_rel_path, ManifestMeta, RemotePackPreview,
    RemoteSet, RemoteSetPreview, RemoteSlot, RemoteSource, SnapshotMeta, SourceError, SourceStatus,
    SourcesFile, MAX_MANIFEST_BYTES, MAX_SETS_PER_SOURCE, MAX_SET_BYTES, MAX_SOURCES,
};
use crate::core::models::{Diagnostic, TargetRef};
use crate::core::paths::AppPaths;
use chrono::Utc;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

pub struct StagedFile {
    pub staged_path: PathBuf,
    pub rel_path: String,
}

pub struct PreparedUpdate {
    pub source_id: String,
    pub name: String,
    pub manifest_url: String,
    pub enabled: bool,
    pub priority: u32,
    pub bindings: BTreeMap<String, TargetRef>,
    pub slots: Vec<RemoteSlot>,
    pub set_enabled: BTreeMap<String, bool>,
    pub last_manifest: Option<ManifestMeta>,
    pub sets: Vec<RemoteSet>,
    pub staged_files: Vec<StagedFile>,
    pub staging_dir: PathBuf,
    pub changed: bool,
    pub last_checked_at: i64,
    pub last_success_at: i64,
}

impl PreparedUpdate {
    pub fn into_source(self) -> RemoteSource {
        RemoteSource {
            id: self.source_id,
            name: self.name,
            manifest_url: self.manifest_url,
            enabled: self.enabled,
            priority: self.priority,
            bindings: self.bindings,
            slots: self.slots,
            set_enabled: self.set_enabled,
            last_manifest: self.last_manifest,
            sets: self.sets,
            status: SourceStatus::Ok,
            last_error: None,
            last_checked_at: Some(self.last_checked_at),
            last_success_at: Some(self.last_success_at),
        }
    }

    pub fn cleanup(&self) {
        let _ = fs::remove_dir_all(&self.staging_dir);
    }
}

fn diag(issue: &SourceIssue, source_id: &str) -> Diagnostic {
    error(issue, owner_source(source_id))
}

fn diag_set(issue: &SourceIssue, source_id: &str, set_id: &str) -> Diagnostic {
    error(issue, owner_set(source_id, set_id))
}

fn manifest_from_source(source: &RemoteSource) -> Option<ParsedManifest> {
    if source.sets.is_empty() {
        return None;
    }
    Some(ParsedManifest {
        name: source.name.clone(),
        version: source
            .last_manifest
            .as_ref()
            .and_then(|m| m.version.clone()),
        updated_at: source
            .last_manifest
            .as_ref()
            .and_then(|m| m.updated_at.clone()),
        slots: source
            .slots
            .iter()
            .map(|slot| super::manifest::ManifestSlot {
                id: slot.id.clone(),
                name: slot.name.clone(),
            })
            .collect(),
        sets: source
            .sets
            .iter()
            .map(|set| ManifestSet {
                id: set.id.clone(),
                name: set.name.clone(),
                behavior: set.behavior,
                format: set.format,
                url: set.url.clone(),
                intent: set.intent.clone(),
                interval_hours: set.interval_hours,
                pinned_sha256: set.pinned_sha256.clone(),
            })
            .collect(),
    })
}

pub async fn preview_manifest(url: &str) -> Result<RemotePackPreview, Vec<Diagnostic>> {
    let url = url.trim();
    let fetched = fetch_url(url, MAX_MANIFEST_BYTES, None, None)
        .await
        .map_err(|issue| vec![diag(&issue, "preview")])?;
    let manifest = parse_manifest(&fetched.bytes).map_err(|issue| vec![diag(&issue, "preview")])?;
    Ok(RemotePackPreview {
        name: manifest.name,
        version: manifest.version,
        updated_at: manifest.updated_at,
        slots: manifest
            .slots
            .iter()
            .map(|slot| RemoteSlot {
                id: slot.id.clone(),
                name: slot.name.clone(),
            })
            .collect(),
        sets: manifest
            .sets
            .iter()
            .map(|set| RemoteSetPreview {
                id: set.id.clone(),
                name: set.name.clone(),
                behavior: set.behavior,
                format: set.format,
                intent: set.intent.clone(),
                interval_hours: set.interval_hours,
                pinned_sha256: set.pinned_sha256.clone(),
                url: redact_url(&set.url),
            })
            .collect(),
        diagnostics: Vec::new(),
    })
}

pub(super) fn slot_bindings(
    manifest: &ParsedManifest,
    existing: Option<&RemoteSource>,
    extra_bindings: Option<&BTreeMap<String, TargetRef>>,
) -> Result<BTreeMap<String, TargetRef>, Vec<Diagnostic>> {
    let mut bindings = existing
        .map(|source| source.bindings.clone())
        .unwrap_or_default();
    let valid_slots: HashSet<&str> = manifest.slots.iter().map(|slot| slot.id.as_str()).collect();
    if let Some(extra) = extra_bindings {
        if extra.keys().any(|key| !valid_slots.contains(key.as_str())) {
            return Err(vec![diag(
                &SourceIssue::detail(
                    super::diagnostics::REMOTE_SCHEMA_UNSUPPORTED,
                    "binding references unknown slot",
                ),
                existing.map(|s| s.id.as_str()).unwrap_or("new"),
            )]);
        }
        for (key, value) in extra {
            bindings.insert(key.clone(), value.clone());
        }
    }
    bindings.retain(|key, _| valid_slots.contains(key.as_str()));
    let missing: Vec<&str> = manifest
        .slots
        .iter()
        .filter(|slot| !bindings.contains_key(&slot.id))
        .map(|slot| slot.id.as_str())
        .collect();
    if !missing.is_empty() {
        let source_id = existing.map(|s| s.id.as_str()).unwrap_or("new");
        return Err(vec![diag_set(
            &SourceIssue::new(REMOTE_UNBOUND_SLOT, &[("slots", missing.join(", "))]),
            source_id,
            "",
        )]);
    }
    Ok(bindings)
}

pub async fn prepare_update(
    paths: &AppPaths,
    existing: Option<&RemoteSource>,
    url: &str,
    extra_bindings: Option<&BTreeMap<String, TargetRef>>,
    name_override: Option<&str>,
    priority_override: Option<u32>,
) -> Result<PreparedUpdate, Vec<Diagnostic>> {
    let url = url.trim();
    crate::core::profile_store::validate_remote_url(url).map_err(|detail| {
        vec![diag(
            &SourceIssue::detail(REMOTE_FETCH_FAILED, detail),
            "new",
        )]
    })?;
    ensure_source_paths(paths).map_err(|detail| {
        vec![diag(
            &SourceIssue::detail(super::diagnostics::REMOTE_LIMIT_EXCEEDED, detail),
            "new",
        )]
    })?;
    let source_id = existing.map(|s| s.id.clone()).unwrap_or_else(new_source_id);
    if !super::is_valid_source_id(&source_id) {
        return Err(vec![diag(
            &SourceIssue::detail(
                super::diagnostics::REMOTE_SCHEMA_UNSUPPORTED,
                "invalid source id",
            ),
            &source_id,
        )]);
    }
    let manifest_etag = existing
        .and_then(|s| s.last_manifest.as_ref())
        .and_then(|m| m.etag.clone());
    let manifest_last_modified = existing
        .and_then(|s| s.last_manifest.as_ref())
        .and_then(|m| m.last_modified.clone());

    let fetched = fetch_url(
        url,
        MAX_MANIFEST_BYTES,
        manifest_etag.as_deref(),
        manifest_last_modified.as_deref(),
    )
    .await
    .map_err(|issue| vec![diag(&issue, &source_id)])?;

    let (manifest, manifest_etag, manifest_last_modified) = if fetched.not_modified {
        match existing.and_then(manifest_from_source) {
            Some(manifest) => (
                manifest,
                fetched.etag.or(manifest_etag),
                fetched.last_modified.or(manifest_last_modified),
            ),
            None => {
                let full = fetch_url(url, MAX_MANIFEST_BYTES, None, None)
                    .await
                    .map_err(|issue| vec![diag(&issue, &source_id)])?;
                let manifest =
                    parse_manifest(&full.bytes).map_err(|issue| vec![diag(&issue, &source_id)])?;
                (manifest, full.etag, full.last_modified)
            }
        }
    } else {
        let manifest =
            parse_manifest(&fetched.bytes).map_err(|issue| vec![diag(&issue, &source_id)])?;
        (manifest, fetched.etag, fetched.last_modified)
    };

    let bindings = slot_bindings(&manifest, existing, extra_bindings)?;
    let staging_dir = paths
        .sources_dir
        .join(".staging")
        .join(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir_all(&staging_dir).map_err(|e| {
        vec![diag(
            &SourceIssue::detail(
                super::diagnostics::REMOTE_LIMIT_EXCEEDED,
                format!("create staging dir failed: {e}"),
            ),
            &source_id,
        )]
    })?;

    let mut set_enabled = existing.map(|s| s.set_enabled.clone()).unwrap_or_default();
    let mut sets = Vec::with_capacity(manifest.sets.len());
    let mut staged_files = Vec::new();
    let mut changed = false;
    let now = Utc::now().timestamp_millis();

    let result: Result<(), Vec<Diagnostic>> = async {
        for set in &manifest.sets {
            if sets.len() >= MAX_SETS_PER_SOURCE {
                return Err(vec![diag_set(
                    &SourceIssue::detail(REMOTE_LIMIT_EXCEEDED, "too many sets"),
                    &source_id,
                    &set.id,
                )]);
            }
            let existing_set = existing
                .and_then(|source| source.sets.iter().find(|item| item.id == set.id).cloned());
            let enabled = set_enabled.get(&set.id).copied().unwrap_or(true);
            let existing_snapshot_valid = existing_set.as_ref().is_some_and(|old| {
                old.snapshot
                    .as_ref()
                    .is_some_and(|meta| verify_snapshot(paths, &source_id, old, meta).is_ok())
            });
            let pin_ok_for_cache = match set.pinned_sha256.as_ref() {
                Some(pin) => existing_set
                    .as_ref()
                    .and_then(|old| old.snapshot.as_ref())
                    .is_some_and(|meta| &meta.sha256 == pin),
                None => true,
            };
            let can_conditional = existing_snapshot_valid
                && pin_ok_for_cache
                && existing_set.as_ref().is_some_and(|old| {
                    old.url == set.url
                        && old.behavior == set.behavior
                        && old.format == set.format
                        && (old.etag.is_some() || old.last_modified.is_some())
                });
            let old_etag = existing_set.as_ref().and_then(|old| old.etag.clone());
            let old_last_modified = existing_set
                .as_ref()
                .and_then(|old| old.last_modified.clone());
            let mut response = fetch_url(
                &set.url,
                MAX_SET_BYTES,
                if can_conditional {
                    old_etag.as_deref()
                } else {
                    None
                },
                if can_conditional {
                    old_last_modified.as_deref()
                } else {
                    None
                },
            )
            .await
            .map_err(|issue| vec![diag_set(&issue, &source_id, &set.id)])?;

            if response.not_modified {
                let cache_ok = existing_snapshot_valid && pin_ok_for_cache;
                if !cache_ok {
                    response = fetch_url(&set.url, MAX_SET_BYTES, None, None)
                        .await
                        .map_err(|issue| vec![diag_set(&issue, &source_id, &set.id)])?;
                } else {
                    let old = existing_set.as_ref().expect("existing set for 304");
                    let mut next = old.clone();
                    next.name = set.name.clone();
                    next.behavior = set.behavior;
                    next.format = set.format;
                    next.url = set.url.clone();
                    next.intent = set.intent.clone();
                    next.interval_hours = set.interval_hours;
                    next.pinned_sha256 = set.pinned_sha256.clone();
                    next.enabled = enabled;
                    next.etag = response.etag.clone().or(old.etag.clone());
                    next.last_modified =
                        response.last_modified.clone().or(old.last_modified.clone());
                    sets.push(next);
                    continue;
                }
            }
            if response.not_modified {
                return Err(vec![diag_set(
                    &SourceIssue::detail(REMOTE_FETCH_FAILED, "unexpected 304"),
                    &source_id,
                    &set.id,
                )]);
            }
            let bytes = response.bytes;
            let sha = sha256_hex(&bytes);
            if let Some(pin) = set.pinned_sha256.as_ref() {
                if pin != &sha {
                    return Err(vec![diag_set(
                        &SourceIssue::new(REMOTE_SHA_MISMATCH, &[("setId", set.id.clone())]),
                        &source_id,
                        &set.id,
                    )]);
                }
            }
            let parsed =
                validate_set_content(set.format, set.behavior, &bytes).map_err(|issue| {
                    let mapped = if issue.code == super::diagnostics::REMOTE_BEHAVIOR_MISMATCH
                        || issue.code == super::diagnostics::REMOTE_UNSUPPORTED_RULE_TYPE
                    {
                        issue
                    } else {
                        issue
                    };
                    vec![diag_set(&mapped, &source_id, &set.id)]
                })?;
            let rel_path = snapshot_rel_path(&source_id, &set.id, &sha, set.format);
            let staged_path = staging_dir.join(format!("{}.{}", set.id, set.format.ext()));
            fs::write(&staged_path, &bytes).map_err(|e| {
                vec![diag_set(
                    &SourceIssue::detail(
                        super::diagnostics::REMOTE_LIMIT_EXCEEDED,
                        format!("write staged snapshot failed: {e}"),
                    ),
                    &source_id,
                    &set.id,
                )]
            })?;
            let old_sha = existing_set
                .as_ref()
                .and_then(|old| old.snapshot.as_ref())
                .map(|meta| meta.sha256.clone());
            let set_changed = old_sha.as_deref() != Some(sha.as_str())
                || existing_set.as_ref().is_none_or(|old| {
                    old.behavior != set.behavior
                        || old.format != set.format
                        || old.url != set.url
                        || old.intent != set.intent
                        || old.enabled != enabled
                });
            if set_changed {
                changed = true;
            }
            let previous = if set_changed {
                existing_set
                    .as_ref()
                    .and_then(|old| old.snapshot.clone())
                    .or_else(|| existing_set.as_ref().and_then(|old| old.previous.clone()))
            } else {
                existing_set.as_ref().and_then(|old| old.previous.clone())
            };
            let snapshot = SnapshotMeta {
                sha256: sha.clone(),
                path: rel_path.clone(),
                bytes: bytes.len() as u64,
                fetched_at: now,
            };
            staged_files.push(StagedFile {
                staged_path,
                rel_path,
            });
            sets.push(RemoteSet {
                id: set.id.clone(),
                name: set.name.clone(),
                behavior: set.behavior,
                format: set.format,
                url: set.url.clone(),
                intent: set.intent.clone(),
                interval_hours: set.interval_hours,
                pinned_sha256: set.pinned_sha256.clone(),
                enabled,
                snapshot: Some(snapshot),
                previous,
                entry_count: parsed.entry_count,
                etag: response.etag,
                last_modified: response.last_modified,
            });
            set_enabled.insert(set.id.clone(), enabled);
        }
        Ok(())
    }
    .await;

    if let Err(diags) = result {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(diags);
    }

    if let Some(old) = existing {
        let old_ids: Vec<&str> = old.sets.iter().map(|set| set.id.as_str()).collect();
        let new_ids: Vec<&str> = sets.iter().map(|set| set.id.as_str()).collect();
        if old_ids != new_ids {
            changed = true;
        }
    }

    let candidate_source = RemoteSource {
        id: source_id.clone(),
        name: name_override
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| existing.map(|s| s.name.clone()))
            .unwrap_or_else(|| manifest.name.clone()),
        manifest_url: url.to_string(),
        enabled: existing.map(|s| s.enabled).unwrap_or(true),
        priority: priority_override
            .or_else(|| existing.map(|s| s.priority))
            .unwrap_or(0),
        bindings: bindings.clone(),
        slots: manifest
            .slots
            .iter()
            .map(|slot| RemoteSlot {
                id: slot.id.clone(),
                name: slot.name.clone(),
            })
            .collect(),
        set_enabled: set_enabled.clone(),
        last_manifest: None,
        sets: sets.clone(),
        status: SourceStatus::Ok,
        last_error: None,
        last_checked_at: Some(now),
        last_success_at: Some(now),
    };
    let added_bytes: u64 = staged_files
        .iter()
        .filter_map(|file| fs::metadata(&file.staged_path).ok().map(|m| m.len()))
        .sum();
    if let Err(err) = ensure_budget(paths, &candidate_source, added_bytes) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(vec![diag(
            &SourceIssue::detail(REMOTE_LIMIT_EXCEEDED, err),
            &source_id,
        )]);
    }
    if existing.is_none() {
        let existing_count = match super::store::load_sources_outcome(paths) {
            super::store::SourcesLoadOutcome::Ok(file)
            | super::store::SourcesLoadOutcome::Recovered { value: file, .. } => file.sources.len(),
            _ => 0,
        };
        if existing_count >= MAX_SOURCES {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(vec![diag(
                &SourceIssue::detail(
                    REMOTE_LIMIT_EXCEEDED,
                    format!("too many remote sources (max {MAX_SOURCES})"),
                ),
                &source_id,
            )]);
        }
    }

    Ok(PreparedUpdate {
        source_id,
        name: candidate_source.name,
        manifest_url: url.to_string(),
        enabled: candidate_source.enabled,
        priority: candidate_source.priority,
        bindings,
        slots: candidate_source.slots,
        set_enabled,
        last_manifest: Some(ManifestMeta {
            name: manifest.name,
            version: manifest.version,
            updated_at: manifest.updated_at,
            etag: manifest_etag,
            last_modified: manifest_last_modified,
        }),
        sets,
        staged_files,
        staging_dir,
        changed,
        last_checked_at: now,
        last_success_at: now,
    })
}

pub fn update_source_in_file(file: &mut SourcesFile, source: RemoteSource) -> Result<(), String> {
    if let Some(index) = file.sources.iter().position(|item| item.id == source.id) {
        file.sources[index] = source;
    } else {
        if file.sources.len() >= MAX_SOURCES {
            return Err(format!("too many remote sources (max {MAX_SOURCES})"));
        }
        file.sources.push(source);
    }
    Ok(())
}

pub fn set_source_status_error(source: &mut RemoteSource, code: &str, message: String) {
    source.status = SourceStatus::Error;
    source.last_error = Some(SourceError {
        code: code.to_string(),
        message,
        at: Utc::now().timestamp_millis(),
    });
    source.last_checked_at = Some(Utc::now().timestamp_millis());
}

pub fn mark_source_error(source: &mut RemoteSource, diags: &[Diagnostic]) {
    let message = diags
        .first()
        .map(|d| super::diagnostics::message_for(&d.code, &d.params))
        .unwrap_or_else(|| "remote update failed".to_string());
    let code = diags
        .first()
        .map(|d| d.code.clone())
        .unwrap_or_else(|| REMOTE_FETCH_FAILED.to_string());
    set_source_status_error(source, &code, message);
}
