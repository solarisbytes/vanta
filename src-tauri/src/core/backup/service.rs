use crate::core::backup::config::{
    self, is_channel_configured, BackendConfig, BackupChannel, BackupConfigPatch,
};
use crate::core::backup::crypto;
use crate::core::backup::models::{
    BackupChannelFailure, BackupConfigView, BackupResult, RemoteSnapshotInfo, RestorePreview,
    RestoreResult,
};
use crate::core::backup::{store_from_config, BackupStore};
use crate::core::manager::CoreManager;
use crate::core::policy::filter::InfoNodeFilter;
use crate::core::snapshot::{self, SnapshotPayload};
use crate::core::version::app_version;
use crate::t;
use chrono::Utc;
use std::collections::HashSet;
use tauri::{AppHandle, Emitter};
use zeroize::Zeroizing;

/// Decide which of this device's old snapshots to delete after uploading
/// `current_file`, keeping the newest `keep_snapshots` including the new file.
pub fn plan_retention(
    files: &[String],
    device_id: &str,
    current_file: &str,
    keep_snapshots: u32,
) -> Vec<String> {
    if keep_snapshots == 0 {
        return Vec::new();
    }
    let mut own: Vec<snapshot::SnapshotFileInfo> = files
        .iter()
        .filter_map(|name| snapshot::parse_snapshot_file_name(name))
        .filter(|info| info.device_id == device_id && info.file_name != current_file)
        .collect();
    own.sort_by_key(|info| std::cmp::Reverse(info.created_at));
    let keep_older = (keep_snapshots as usize).saturating_sub(1);
    own.into_iter()
        .skip(keep_older)
        .map(|info| info.file_name)
        .collect()
}

fn build_store(
    core: &CoreManager,
    channel: &BackupChannel,
) -> Result<Box<dyn BackupStore>, String> {
    store_from_config(&channel.backend, &channel.secret, &core.paths.root)
}

/// Lazily pull a channel's secret from the OS keyring right before it is used.
/// Unknown channels (e.g. an unsaved draft in the editor) are ignored.
async fn load_channel_secret(core: &CoreManager, channel_id: &str) -> Result<(), String> {
    let snapshot = {
        let guard = core.backup.lock().await;
        let Some(channel) = guard
            .channels
            .iter()
            .find(|channel| channel.id == channel_id)
        else {
            return Ok(());
        };
        if channel.secret_loaded {
            return Ok(());
        }
        channel.clone()
    };
    let mut loaded = snapshot;
    loaded.ensure_secret_loaded()?;
    let mut guard = core.backup.lock().await;
    if let Some(channel) = guard
        .channels
        .iter_mut()
        .find(|channel| channel.id == channel_id && !channel.secret_loaded)
    {
        channel.secret = loaded.secret;
        channel.has_keyring_secret = loaded.has_keyring_secret;
        channel.secret_loaded = loaded.secret_loaded;
        channel.secret_from_keyring = loaded.secret_from_keyring;
        channel.secret_dirty = loaded.secret_dirty;
    }
    Ok(())
}

/// Resolve a channel and lazily load its secret.
async fn load_channel(core: &CoreManager, channel_id: &str) -> Result<BackupChannel, String> {
    let exists = {
        let guard = core.backup.lock().await;
        guard
            .channels
            .iter()
            .any(|channel| channel.id == channel_id)
    };
    if !exists {
        return Err(t!("backup.service.backupChannelNotFound"));
    }
    load_channel_secret(core, channel_id).await?;
    let guard = core.backup.lock().await;
    guard
        .channels
        .iter()
        .find(|channel| channel.id == channel_id)
        .cloned()
        .ok_or_else(|| t!("backup.service.backupChannelNotFound"))
}

/// Single passphrase resolver: prefers an explicit one-shot override, then
/// falls back to lazily loading the OS Keychain entry.
fn explicit_encryption_passphrase(provided: Option<String>) -> Option<Zeroizing<String>> {
    provided
        .filter(|value| !value.is_empty())
        .map(Zeroizing::new)
}

async fn resolve_encryption_passphrase(
    core: &CoreManager,
    provided: Option<String>,
) -> Result<Option<Zeroizing<String>>, String> {
    if let Some(value) = explicit_encryption_passphrase(provided) {
        return Ok(Some(value));
    }
    let mut guard = core.backup.lock().await;
    guard.ensure_encryption_passphrase_loaded()?;
    if guard.encryption_passphrase.is_empty() {
        Ok(None)
    } else {
        Ok(Some(guard.encryption_passphrase.clone()))
    }
}

async fn resolve_download_passphrase(
    core: Option<&CoreManager>,
    passphrase: Option<Zeroizing<String>>,
) -> Result<Zeroizing<String>, String> {
    if let Some(passphrase) = passphrase {
        return Ok(passphrase);
    }
    let Some(core) = core else {
        return Err(t!("backup.crypto.passphraseRequired"));
    };
    resolve_encryption_passphrase(core, None)
        .await?
        .ok_or_else(|| t!("backup.crypto.passphraseRequired"))
}

async fn download_snapshot(
    core: Option<&CoreManager>,
    store: &dyn BackupStore,
    file_name: &str,
    encryption_enabled: bool,
    allow_plaintext_restore: bool,
    passphrase: Option<Zeroizing<String>>,
) -> Result<SnapshotPayload, String> {
    let info = snapshot::parse_snapshot_file_name(file_name)
        .ok_or_else(|| t!("backup.folder.backupInvalidFileName"))?;
    if !info.encrypted && encryption_enabled && !allow_plaintext_restore {
        return Err(t!("backup.service.plaintextRestoreBlocked"));
    }
    let bytes = store
        .get(file_name, snapshot::MAX_SNAPSHOT_FILE_BYTES)
        .await?;
    let plaintext = if info.encrypted || crypto::is_encrypted_envelope(&bytes) {
        // Resolve the keychain passphrase only when the payload is actually
        // encrypted, so plaintext previews/restores never touch the keychain.
        let passphrase = resolve_download_passphrase(core, passphrase).await?;
        crypto::decrypt_bytes_async(bytes, passphrase, snapshot::MAX_PLAINTEXT_BYTES).await?
    } else {
        Zeroizing::new(bytes)
    };
    snapshot::decode_snapshot(plaintext.as_slice())
}

pub async fn test_connection(
    core: &CoreManager,
    channel_id: Option<String>,
    mut backend: BackendConfig,
    secret: Option<String>,
) -> Result<(), String> {
    backend.normalize();
    let secret = match secret {
        Some(value) if !value.trim().is_empty() => value,
        _ => match channel_id.as_deref() {
            Some(id) => {
                load_channel_secret(core, id).await?;
                let current = core.backup.lock().await;
                current
                    .channels
                    .iter()
                    .find(|channel| channel.id == id)
                    .filter(|channel| channel.backend.kind() == backend.kind())
                    .map(|channel| channel.secret.clone())
                    .unwrap_or_default()
            }
            None => String::new(),
        },
    };
    let store = store_from_config(&backend, &secret, &core.paths.root)?;
    store.probe().await
}

pub async fn save_config(
    core: &CoreManager,
    patch: &BackupConfigPatch,
) -> Result<BackupConfigView, String> {
    // Serialise with backup/restore so a running backup cannot persist status
    // (last_backup_at / last_error) for a different connection configuration.
    let _operation = core.backup_lock.lock().await;
    let mut guard = core.backup.lock().await;
    let mut candidate = guard.clone();
    let removed_accounts = config::apply_patch_deferred(&mut candidate, patch, &core.paths.root)?;
    // Explicit user save: move fallback plaintext secrets into the OS keyring
    // (never done on load, so startup stays authorization-free).
    for channel in &mut candidate.channels {
        if !channel.secret.is_empty() && !channel.secret_from_keyring && !channel.secret_dirty {
            channel.secret_dirty = true;
        }
    }
    config::save_config(&core.paths, &mut candidate)?;
    for account in removed_accounts {
        config::delete_keyring_secret(&account);
    }
    *guard = candidate;
    Ok(config::to_view(&guard))
}

/// Apply one backup run's outcome to the persisted config and return the
/// aggregated failure summary (if any).
fn apply_backup_outcome(
    config: &mut config::BackupConfig,
    succeeded_ids: &[String],
    failed_channels: &[BackupChannelFailure],
    targeted: bool,
    now: i64,
) -> Option<String> {
    let summary_error = summarize_failures(failed_channels);
    for channel in &mut config.channels {
        if succeeded_ids.contains(&channel.id) {
            channel.last_backup_at = now;
            channel.last_error = None;
        } else if let Some(failure) = failed_channels
            .iter()
            .find(|failure| failure.channel_id == channel.id)
        {
            channel.last_error = Some(failure.error.clone());
        }
    }
    if !succeeded_ids.is_empty() {
        config.last_backup_at = now;
    }
    if !targeted {
        config.last_error = summary_error.clone();
    }
    summary_error
}

fn summarize_failures(failed_channels: &[BackupChannelFailure]) -> Option<String> {
    if failed_channels.is_empty() {
        return None;
    }
    let mut messages: Vec<String> = Vec::new();
    for failure in failed_channels {
        if !messages.contains(&failure.error) {
            messages.push(failure.error.clone());
        }
    }
    Some(messages.join("; "))
}

/// Upload the snapshot to every ready channel (or only `channel_id` when
/// given) so configured destinations stay in sync when they are reachable.
pub async fn backup_now(
    core: &CoreManager,
    channel_id: Option<String>,
    passphrase: Option<String>,
) -> Result<BackupResult, String> {
    let _operation = core.backup_lock.lock().await;
    let targeted = channel_id.is_some();
    let (candidate_ids, encryption_enabled): (Vec<String>, bool) = {
        let guard = core.backup.lock().await;
        let ids = match channel_id.as_deref() {
            Some(id) => {
                let Some(channel) = guard.channels.iter().find(|channel| channel.id == id) else {
                    return Err(t!("backup.service.backupChannelNotFound"));
                };
                if !is_channel_configured(channel) {
                    return Err(t!("backup.service.backupChannelIncomplete"));
                }
                vec![channel.id.clone()]
            }
            None => guard
                .channels
                .iter()
                .filter(|channel| is_channel_configured(channel))
                .map(|channel| channel.id.clone())
                .collect(),
        };
        (ids, guard.encryption_enabled)
    };
    if candidate_ids.is_empty() {
        return Err(t!("backup.service.addBackupChannelFirst"));
    }
    // Fail closed: never downgrade an encrypted backup (including auto-backup) to plaintext.
    if let Some(ref provided) = passphrase {
        if !provided.is_empty() {
            crypto::validate_passphrase_strength(provided)?;
        }
    }
    let resolved_passphrase = if encryption_enabled {
        let resolved = match resolve_encryption_passphrase(core, passphrase).await {
            Ok(Some(passphrase)) => Ok(passphrase),
            Ok(None) => Err(t!("backup.service.encryptionPassphraseMissing")),
            Err(err) => Err(err),
        };
        match resolved {
            Ok(passphrase) => Some(passphrase),
            Err(err) => {
                let mut guard = core.backup.lock().await;
                guard.last_error = Some(err.clone());
                let _ = config::save_config(&core.paths, &mut guard);
                return Err(err);
            }
        }
    } else {
        None
    };
    // Load keyring secrets only now that a backup is actually running.
    let mut failed_channels: Vec<BackupChannelFailure> = Vec::new();
    let mut load_failed_ids: HashSet<String> = HashSet::new();
    for channel_id in &candidate_ids {
        if let Err(err) = load_channel_secret(core, channel_id).await {
            load_failed_ids.insert(channel_id.clone());
            failed_channels.push(BackupChannelFailure {
                channel_id: channel_id.clone(),
                error: err,
            });
        }
    }
    let config = { core.backup.lock().await.clone() };
    let channels: Vec<BackupChannel> = config
        .channels
        .iter()
        .filter(|channel| {
            candidate_ids.contains(&channel.id)
                && is_channel_configured(channel)
                && !load_failed_ids.contains(&channel.id)
        })
        .cloned()
        .collect();
    if channels.is_empty() {
        let mut guard = core.backup.lock().await;
        let summary_error = apply_backup_outcome(
            &mut guard,
            &[],
            &failed_channels,
            targeted,
            Utc::now().timestamp_millis(),
        )
        .unwrap_or_else(|| t!("backup.service.addBackupChannelFirst"));
        let _ = config::save_config(&core.paths, &mut guard);
        return Err(summary_error);
    }

    // Capture a coherent point-in-time snapshot under the state write gate so
    // every channel receives the exact same snapshot payload.
    let payload = {
        let _gate = core.state_lock.lock().await;
        snapshot::export_snapshot(&core.paths, &config.device_id, &app_version())?
    };

    let encoded_bytes = Zeroizing::new(snapshot::encode_snapshot(&payload)?);
    let (prepared_bytes, is_encrypted): (Zeroizing<Vec<u8>>, bool) = match resolved_passphrase {
        Some(pass) => (
            Zeroizing::new(crypto::encrypt_bytes_async(encoded_bytes, pass).await?),
            true,
        ),
        None => (encoded_bytes, false),
    };

    let mut succeeded_ids: Vec<String> = Vec::new();
    let mut summary: Option<BackupResult> = None;
    let mut total_pruned = 0usize;

    for channel in &channels {
        let outcome = match build_store(core, channel) {
            Ok(store) => {
                upload_snapshot_bytes(
                    &config.device_id,
                    config.keep_snapshots,
                    store.as_ref(),
                    &payload,
                    prepared_bytes.as_slice(),
                    is_encrypted,
                )
                .await
            }
            Err(err) => Err(err),
        };
        match outcome {
            Ok(result) => {
                total_pruned += result.pruned;
                succeeded_ids.push(channel.id.clone());
                if summary.is_none() {
                    summary = Some(result);
                }
            }
            Err(err) => failed_channels.push(BackupChannelFailure {
                channel_id: channel.id.clone(),
                error: err,
            }),
        }
    }

    let now = Utc::now().timestamp_millis();
    let summary_error = {
        let mut guard = core.backup.lock().await;
        let summary_error =
            apply_backup_outcome(&mut guard, &succeeded_ids, &failed_channels, targeted, now);
        let _ = config::save_config(&core.paths, &mut guard);
        summary_error
    };

    let Some(mut result) = summary else {
        return Err(summary_error.unwrap_or_else(|| {
            failed_channels
                .first()
                .map(|failure| failure.error.clone())
                .unwrap_or_else(|| t!("backup.service.addBackupChannelFirst"))
        }));
    };
    result.pruned = total_pruned;
    result.succeeded_channel_ids = succeeded_ids;
    result.failed_channels = failed_channels;
    Ok(result)
}

#[cfg(test)]
async fn upload_snapshot(
    device_id: &str,
    keep_snapshots: u32,
    store: &dyn BackupStore,
    payload: &SnapshotPayload,
) -> Result<BackupResult, String> {
    let encoded = Zeroizing::new(snapshot::encode_snapshot(payload)?);
    upload_snapshot_bytes(
        device_id,
        keep_snapshots,
        store,
        payload,
        encoded.as_slice(),
        false,
    )
    .await
}

async fn upload_snapshot_bytes(
    device_id: &str,
    keep_snapshots: u32,
    store: &dyn BackupStore,
    payload: &SnapshotPayload,
    encoded: &[u8],
    encrypted: bool,
) -> Result<BackupResult, String> {
    let profile_count = payload.profiles.len();
    let size_bytes = encoded.len() as u64;
    let file_name = snapshot::snapshot_file_name_for(device_id, payload.created_at, encrypted);

    // Immutable, uniquely named object: retries are idempotent and never touch other devices.
    store.put(&file_name, encoded).await?;

    // Best-effort retention of this device's old snapshots only.
    let mut pruned = 0usize;
    if keep_snapshots > 0 {
        if let Ok(files) = store.list().await {
            let expired = plan_retention(&files, device_id, &file_name, keep_snapshots);
            if !expired.is_empty() {
                pruned = store.delete_many(&expired).await;
            }
        }
    }

    Ok(BackupResult {
        file_name,
        created_at: payload.created_at,
        size_bytes,
        profile_count,
        pruned,
        succeeded_channel_ids: Vec::new(),
        failed_channels: Vec::new(),
    })
}

async fn list_snapshots_from_store(
    store: &dyn BackupStore,
    device_id: &str,
) -> Result<Vec<RemoteSnapshotInfo>, String> {
    let files = store.list().await?;
    let mut snapshots: Vec<RemoteSnapshotInfo> = files
        .iter()
        .filter_map(|name| snapshot::parse_snapshot_file_name(name))
        .map(|info| RemoteSnapshotInfo {
            is_current_device: info.device_id == device_id,
            file_name: info.file_name,
            device_id: info.device_id,
            created_at: info.created_at,
            revision: info.revision,
            encrypted: info.encrypted,
        })
        .collect();
    snapshots.sort_by_key(|snapshot| std::cmp::Reverse(snapshot.created_at));
    Ok(snapshots)
}

pub async fn list_snapshots(
    core: &CoreManager,
    channel_id: String,
) -> Result<Vec<RemoteSnapshotInfo>, String> {
    let channel = load_channel(core, &channel_id).await?;
    let device_id = { core.backup.lock().await.device_id.clone() };
    let store = build_store(core, &channel)?;
    list_snapshots_from_store(store.as_ref(), &device_id).await
}

#[cfg(test)]
async fn preview_restore_from_store(
    paths: &crate::core::paths::AppPaths,
    store: &dyn BackupStore,
    file_name: &str,
    overwrite_existing: bool,
) -> Result<RestorePreview, String> {
    let payload = download_snapshot(None, store, file_name, false, true, None).await?;
    Ok(snapshot::build_restore_preview(
        paths,
        file_name,
        &payload,
        overwrite_existing,
    ))
}

pub async fn preview_restore(
    core: &CoreManager,
    channel_id: String,
    file_name: String,
    overwrite_existing: bool,
    passphrase: Option<String>,
) -> Result<RestorePreview, String> {
    let channel = load_channel(core, &channel_id).await?;
    let (encryption_enabled, allow_plaintext_restore) = {
        let guard = core.backup.lock().await;
        (guard.encryption_enabled, guard.allow_plaintext_restore)
    };
    let store = build_store(core, &channel)?;
    let payload = download_snapshot(
        Some(core),
        store.as_ref(),
        &file_name,
        encryption_enabled,
        allow_plaintext_restore,
        explicit_encryption_passphrase(passphrase),
    )
    .await?;
    let mut preview =
        snapshot::build_restore_preview(&core.paths, &file_name, &payload, overwrite_existing);
    let (current_composition, info_node_filter, filter_info_nodes) = {
        let settings = core.settings.lock().await;
        (
            settings.composition.clone(),
            InfoNodeFilter::from_settings(&settings),
            settings.filter_info_nodes,
        )
    };
    let current_overrides = core.overrides.lock().await.clone();
    let plan = plan_restore(
        &core.paths,
        &payload,
        &preview,
        &current_composition,
        &current_overrides,
        overwrite_existing,
    );
    let policy_overrides = match (&plan.snapshot_overrides, plan.will_apply_global_overrides) {
        (Some(crate::core::snapshot::SnapshotOverrides::V2(v2)), true) => v2.clone(),
        _ => current_overrides.clone(),
    };
    let composed = core.compose_for_with_labels_and_overrides(
        &plan.effective_composition,
        &plan.candidate_yamls,
        &plan.candidate_labels,
        Some(&policy_overrides),
        &info_node_filter,
    )?;
    let (candidate_overrides, migration_diags) =
        resolve_candidate_overrides(&plan, composed.as_ref().map(|output| &output.topology))?;
    let compiled = crate::core::policy::compile_with_info_node_filter(
        composed.as_ref().map(|output| &output.topology),
        &candidate_overrides,
        filter_info_nodes,
    );
    let mut all_diags = migration_diags;
    all_diags.extend(compiled.diagnostics);
    preview.diagnostics = crate::core::policy::diagnostics::localize_diagnostics(&all_diags);
    Ok(preview)
}

struct RestorePlan {
    has_any_change: bool,
    active_changes: bool,
    will_apply_global_overrides: bool,
    restored_composition: Option<crate::core::models::ProfileComposition>,
    effective_composition: crate::core::models::ProfileComposition,
    candidate_yamls: std::collections::HashMap<String, String>,
    candidate_labels: std::collections::HashMap<String, String>,
    snapshot_overrides: Option<crate::core::snapshot::SnapshotOverrides>,
    fallback_overrides: crate::core::models::OverrideFileV2,
}

fn resolve_candidate_overrides(
    plan: &RestorePlan,
    topology: Option<&crate::core::composer::ComposedTopology>,
) -> Result<
    (
        crate::core::models::OverrideFileV2,
        Vec<crate::core::models::Diagnostic>,
    ),
    String,
> {
    if !plan.will_apply_global_overrides {
        return Ok((plan.fallback_overrides.clone(), Vec::new()));
    }
    match &plan.snapshot_overrides {
        Some(crate::core::snapshot::SnapshotOverrides::V2(v2)) => Ok((v2.clone(), Vec::new())),
        Some(crate::core::snapshot::SnapshotOverrides::V1(v1)) => {
            let base_topology;
            let resolved_topology = match topology {
                Some(topology) => topology,
                // Only an empty composition may migrate against the base topology; never
                // silently migrate against base when the candidate composition failed to build.
                None if plan.effective_composition.is_empty() => {
                    base_topology = crate::core::composer::ComposedTopology::from_base_yaml();
                    &base_topology
                }
                None => return Err(crate::t!("commands.buildTopologyFailed")),
            };
            Ok(crate::core::policy::migrate::migrate_v1_to_v2(
                v1,
                resolved_topology,
            ))
        }
        None => Ok((crate::core::models::OverrideFileV2::default(), Vec::new())),
    }
}

fn plan_restore(
    paths: &crate::core::paths::AppPaths,
    payload: &SnapshotPayload,
    preview: &RestorePreview,
    current_composition: &crate::core::models::ProfileComposition,
    current_overrides: &crate::core::models::OverrideFileV2,
    overwrite_existing: bool,
) -> RestorePlan {
    let applied_ids: std::collections::HashSet<&str> = preview
        .profiles
        .iter()
        .filter(|profile| profile.action != "skip")
        .map(|profile| profile.id.as_str())
        .collect();

    let overrides_missing = !paths.overrides_file.exists();
    let will_apply_global_overrides =
        payload.global_overrides.is_some() && (overwrite_existing || overrides_missing);

    let restored_composition = if current_composition.is_empty() {
        payload.composition.as_ref().and_then(|comp| {
            let available_ids: std::collections::HashSet<String> =
                crate::core::profile_store::load_profiles(paths)
                    .into_iter()
                    .map(|p| p.id)
                    .chain(payload.profiles.iter().map(|p| p.id.clone()))
                    .collect();
            let sources: Vec<_> = comp
                .sources
                .iter()
                .filter(|s| available_ids.contains(&s.profile_id))
                .cloned()
                .collect();
            (!sources.is_empty()).then_some(crate::core::models::ProfileComposition { sources })
        })
    } else {
        None
    };

    let will_restore_composition = restored_composition.is_some();
    let will_apply_remote_sources = (payload.remote_sources.is_some()
        && (overwrite_existing || !paths.sources_file.exists()))
        || !payload.remote_snapshot_files.is_empty();
    let has_any_change = !applied_ids.is_empty()
        || will_apply_global_overrides
        || will_restore_composition
        || will_apply_remote_sources;

    let effective_composition = restored_composition
        .clone()
        .unwrap_or_else(|| current_composition.clone());
    let active_changes = applied_ids
        .iter()
        .any(|id| effective_composition.contains(id))
        || will_apply_global_overrides
        || will_restore_composition
        || will_apply_remote_sources;

    let candidate_yamls = payload
        .profiles
        .iter()
        .filter(|profile| applied_ids.contains(profile.id.as_str()))
        .map(|profile| (profile.id.clone(), profile.yaml.clone()))
        .collect();

    let candidate_labels = payload
        .profiles
        .iter()
        .filter(|profile| applied_ids.contains(profile.id.as_str()))
        .map(|profile| (profile.id.clone(), profile.name.clone()))
        .collect();

    RestorePlan {
        has_any_change,
        active_changes,
        will_apply_global_overrides,
        restored_composition,
        effective_composition,
        candidate_yamls,
        candidate_labels,
        snapshot_overrides: payload.global_overrides.clone(),
        fallback_overrides: current_overrides.clone(),
    }
}

/// Restore files from `safety_payload` and bring the in-memory settings
/// composition and overrides back in sync with the rolled-back disk state.
/// Does not reload the running core or clear the restore journal; callers do
/// those only after deciding how to report failures.
async fn rollback_restore_state(
    core: &CoreManager,
    safety_payload: &SnapshotPayload,
) -> Result<(), String> {
    snapshot::apply_full_snapshot(&core.paths, safety_payload)?;
    *core.sources.lock().await = crate::core::sources::store::load_sources_for_runtime(&core.paths);
    let composition = match crate::core::profile_store::load_settings_outcome(&core.paths) {
        crate::core::storage::LoadOutcome::Ok(settings)
        | crate::core::storage::LoadOutcome::Recovered {
            value: settings, ..
        } => settings.composition,
        crate::core::storage::LoadOutcome::Missing => Default::default(),
        crate::core::storage::LoadOutcome::Corrupt { err, .. } => return Err(err),
    };
    {
        let mut settings_guard = core.settings.lock().await;
        settings_guard.set_composition(composition);
    }
    let restored_overrides = core.read_global_overrides();
    *core.overrides.lock().await = restored_overrides;
    Ok(())
}

/// Roll back a restore that has not reloaded the runtime yet and build the
/// localized error returned to the caller. A journal that cannot be removed
/// stays in place so startup retries the rollback instead of trusting new state.
async fn failed_restore_rollback_message(
    core: &CoreManager,
    safety_payload: &SnapshotPayload,
    err: String,
) -> String {
    match rollback_restore_state(core, safety_payload).await {
        Ok(()) => match snapshot::clear_restore_journal(&core.paths) {
            Ok(()) => t!("backup.service.restoreApplyRolledBack", err = err),
            Err(clear_err) => t!(
                "backup.service.restoreApplyRolledBack",
                err = format!("{err}; {clear_err}")
            ),
        },
        Err(rollback_err) => t!(
            "backup.service.restoreApplyAndRollbackFailed",
            err = err,
            rollback_err = rollback_err
        ),
    }
}

pub async fn restore_snapshot(
    core: &CoreManager,
    app: &AppHandle,
    channel_id: String,
    file_name: String,
    overwrite_existing: bool,
    passphrase: Option<String>,
) -> Result<RestoreResult, String> {
    let _operation = core.backup_lock.lock().await;
    let channel = load_channel(core, &channel_id).await?;
    let (device_id, encryption_enabled, allow_plaintext_restore) = {
        let guard = core.backup.lock().await;
        (
            guard.device_id.clone(),
            guard.encryption_enabled,
            guard.allow_plaintext_restore,
        )
    };
    let store = build_store(core, &channel)?;
    // Download/decrypt/validate outside the state gate so local mutations are not blocked.
    let payload = download_snapshot(
        Some(core),
        store.as_ref(),
        &file_name,
        encryption_enabled,
        allow_plaintext_restore,
        explicit_encryption_passphrase(passphrase),
    )
    .await?;

    let _apply_gate = core.settings_apply_lock.lock().await;
    let gate = core.state_lock.lock().await;
    let preview =
        snapshot::build_restore_preview(&core.paths, &file_name, &payload, overwrite_existing);
    let current_composition = core.settings.lock().await.composition.clone();
    let current_overrides = core.overrides.lock().await.clone();
    let plan = plan_restore(
        &core.paths,
        &payload,
        &preview,
        &current_composition,
        &current_overrides,
        overwrite_existing,
    );

    if !plan.has_any_change {
        return Ok(RestoreResult {
            applied: 0,
            skipped: preview.profiles.len(),
            reloaded: false,
            validated_with_mihomo: false,
            safety_backup_file: None,
        });
    }

    let policy_overrides = match (&plan.snapshot_overrides, plan.will_apply_global_overrides) {
        (Some(crate::core::snapshot::SnapshotOverrides::V2(v2)), true) => v2.clone(),
        _ => current_overrides.clone(),
    };
    let info_node_filter = core.current_info_node_filter().await;
    let candidate_composed = core.compose_for_with_labels_and_overrides(
        &plan.effective_composition,
        &plan.candidate_yamls,
        &plan.candidate_labels,
        Some(&policy_overrides),
        &info_node_filter,
    )?;
    let (candidate_overrides, migration_diags) = resolve_candidate_overrides(
        &plan,
        candidate_composed.as_ref().map(|output| &output.topology),
    )?;

    let mut validated_with_mihomo = false;
    if plan.active_changes {
        if !core
            .validate_candidate_composition_with_labels(
                &plan.effective_composition,
                &plan.candidate_yamls,
                &plan.candidate_labels,
                &candidate_overrides,
            )
            .await?
        {
            return Err(t!("core.manager.coreValidationUnavailable"));
        }
        validated_with_mihomo = true;
    }

    let safety_payload = snapshot::export_snapshot_local(&core.paths, &device_id, &app_version())?;
    let safety_file = snapshot::write_local_safety_backup(&core.paths, &safety_payload)?;
    snapshot::write_restore_journal(&core.paths, &safety_file)?;

    let resolved_for_write = plan
        .will_apply_global_overrides
        .then_some(&candidate_overrides);
    let outcome = match snapshot::apply_restore_merge_with_overrides(
        &core.paths,
        &payload,
        overwrite_existing,
        resolved_for_write,
    ) {
        Ok(outcome) => outcome,
        Err(err) => {
            return Err(failed_restore_rollback_message(core, &safety_payload, err).await);
        }
    };

    *core.sources.lock().await = crate::core::sources::store::load_sources_for_runtime(&core.paths);
    core.invalidate_compose_cache();
    let mut next_overrides = None;
    if plan.active_changes {
        if let Some(ref restored_comp) = plan.restored_composition {
            let save_result = {
                let mut settings_guard = core.settings.lock().await;
                settings_guard.set_composition(restored_comp.clone());
                let result =
                    crate::core::profile_store::save_settings(&core.paths, &settings_guard);
                if result.is_err() {
                    // The persisted settings still carry the previous composition.
                    settings_guard.set_composition(current_composition.clone());
                }
                result
            };
            if let Err(save_err) = save_result {
                return Err(failed_restore_rollback_message(core, &safety_payload, save_err).await);
            }
        }
        let overrides = core.read_global_overrides();
        *core.overrides.lock().await = overrides.clone();
        next_overrides = Some(overrides);
        if let Err(err) = core.reload_or_start(app).await {
            // Roll back files, composition, and in-memory overrides, then try to restore previous runtime.
            let mut message = t!("backup.service.reloadAfterRestoreFailed", err = err);
            match rollback_restore_state(core, &safety_payload).await {
                Ok(()) => {
                    if let Err(clear_err) = snapshot::clear_restore_journal(&core.paths) {
                        message.push_str(&t!(
                            "backup.service.rollbackFilesFailedSuffix",
                            rollback_err = clear_err
                        ));
                    }
                    if let Err(reload_err) = core.reload_or_start(app).await {
                        message.push_str(&t!(
                            "backup.service.reloadPreviousConfigFailedSuffix",
                            reload_err = reload_err
                        ));
                    }
                }
                Err(rollback_err) => {
                    message.push_str(&t!(
                        "backup.service.rollbackFilesFailedSuffix",
                        rollback_err = rollback_err
                    ));
                }
            }
            let _ = app.emit("profiles-updated", ());
            return Err(message);
        }
    }

    core.invalidate_compose_cache();
    if let Err(clear_err) = snapshot::clear_restore_journal(&core.paths) {
        // A reported success must not leave the rollback journal behind: the next
        // start would otherwise silently undo the restore. Roll back now instead.
        let mut message = t!(
            "backup.service.restoreApplyRolledBack",
            err = clear_err.clone()
        );
        match rollback_restore_state(core, &safety_payload).await {
            Ok(()) => {
                let combined_err = match snapshot::clear_restore_journal(&core.paths) {
                    Ok(()) => clear_err,
                    Err(second_err) => format!("{clear_err}; {second_err}"),
                };
                message = t!("backup.service.restoreApplyRolledBack", err = combined_err);
                if let Err(reload_err) = core.reload_or_start(app).await {
                    message.push_str(&t!(
                        "backup.service.reloadPreviousConfigFailedSuffix",
                        reload_err = reload_err
                    ));
                }
                core.invalidate_compose_cache();
            }
            Err(rollback_err) => {
                message.push_str(&t!(
                    "backup.service.rollbackFilesFailedSuffix",
                    rollback_err = rollback_err
                ));
            }
        }
        let _ = app.emit("profiles-updated", ());
        return Err(message);
    }
    if plan.will_apply_global_overrides && !migration_diags.is_empty() {
        let _ = crate::core::profile_store::save_migration_report(&core.paths, &migration_diags);
        *core.migration_report.lock().await = Some(migration_diags);
    }
    drop(gate);
    {
        let mut guard = core.backup.lock().await;
        guard.last_restore_at = Utc::now().timestamp_millis();
        guard.last_restore_snapshot_at = payload.created_at;
        guard.last_restore_channel_id = channel_id;
        let _ = config::save_config(&core.paths, &mut guard);
    }
    let _ = app.emit("profiles-updated", ());
    if let Some(overrides) = next_overrides {
        let revision = core.next_overrides_revision();
        let _ = app.emit(
            "overrides-updated",
            crate::core::models::OverridesUpdatedEvent {
                overrides,
                revision,
                source: "restore".to_string(),
            },
        );
    }

    Ok(RestoreResult {
        applied: outcome.applied.len(),
        skipped: outcome.skipped,
        reloaded: plan.active_changes,
        validated_with_mihomo,
        safety_backup_file: Some(safety_file),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        download_snapshot, list_snapshots_from_store, plan_retention, preview_restore_from_store,
        resolve_candidate_overrides, upload_snapshot, RestorePlan,
    };
    use crate::core::backup::{is_safe_file_name, BackupStore};
    use crate::core::models::{CompositionSource, CompositionSourceMode, ProfileComposition};
    use crate::core::paths::AppPaths;
    use crate::core::snapshot::{self, export_snapshot, snapshot_file_name, SnapshotPayload};
    use async_trait::async_trait;
    use std::collections::HashMap;
    use std::fs;
    use std::sync::Mutex;
    use uuid::Uuid;

    #[derive(Default)]
    struct MockStore {
        objects: Mutex<HashMap<String, Vec<u8>>>,
    }

    #[async_trait]
    impl BackupStore for MockStore {
        async fn probe(&self) -> Result<(), String> {
            Ok(())
        }

        async fn list(&self) -> Result<Vec<String>, String> {
            Ok(self.objects.lock().unwrap().keys().cloned().collect())
        }

        async fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
            self.objects
                .lock()
                .unwrap()
                .insert(name.to_string(), bytes.to_vec());
            Ok(())
        }

        async fn get(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
            let guard = self.objects.lock().unwrap();
            let bytes = guard
                .get(name)
                .ok_or_else(|| format!("对象不存在：{name}"))?;
            if bytes.len() > max_bytes {
                return Err("备份文件超过大小上限".to_string());
            }
            Ok(bytes.clone())
        }

        async fn delete(&self, name: &str) -> Result<(), String> {
            self.objects.lock().unwrap().remove(name);
            Ok(())
        }
    }

    #[test]
    fn retention_keeps_current_newest_and_other_devices() {
        let base = 1_700_000_000_000_i64;
        let own: Vec<String> = (1..=4)
            .map(|index| snapshot_file_name("deviceabc123", base + index * 1000))
            .collect();
        let current = snapshot_file_name("deviceabc123", base + 5 * 1000);
        let other = snapshot_file_name("otherdevice1", base + 9 * 1000);
        let files = vec![
            own[0].clone(),
            own[1].clone(),
            own[2].clone(),
            own[3].clone(),
            current.clone(),
            other.clone(),
        ];

        let mut delete = plan_retention(&files, "deviceabc123", &current, 3);
        delete.sort();
        let mut expected = vec![own[0].clone(), own[1].clone()];
        expected.sort();
        assert_eq!(delete, expected);

        let delete_all_older = plan_retention(&files, "deviceabc123", &current, 1);
        assert_eq!(delete_all_older.len(), 4);
        assert!(!delete_all_older.contains(&current));
        assert!(!delete_all_older.contains(&other));

        assert!(plan_retention(&files, "deviceabc123", &current, 0).is_empty());
    }

    #[test]
    fn legacy_v1_restore_requires_topology_unless_composition_is_empty() {
        let base_plan = RestorePlan {
            has_any_change: true,
            active_changes: true,
            will_apply_global_overrides: true,
            restored_composition: None,
            effective_composition: ProfileComposition {
                sources: vec![CompositionSource {
                    profile_id: "p1".into(),
                    mode: CompositionSourceMode::Full,
                    dialer_proxy: None,
                }],
            },
            candidate_yamls: HashMap::new(),
            candidate_labels: HashMap::new(),
            snapshot_overrides: Some(snapshot::SnapshotOverrides::V1(
                crate::core::models::LegacyOverrideConfigV1::default(),
            )),
            fallback_overrides: crate::core::models::OverrideFileV2::default(),
        };
        assert!(resolve_candidate_overrides(&base_plan, None).is_err());

        let empty_composition_plan = RestorePlan {
            effective_composition: ProfileComposition::default(),
            ..base_plan
        };
        assert!(resolve_candidate_overrides(&empty_composition_plan, None).is_ok());
    }

    #[tokio::test]
    async fn mock_store_backup_list_preview_restore_flow() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-backup-service-test-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::resolve(dir.clone()).unwrap();
        let store = MockStore::default();
        let device_id = "deviceabc123";

        let payload = export_snapshot(&paths, device_id, "0.4.0").unwrap();
        let result = upload_snapshot(device_id, 1, &store, &payload)
            .await
            .unwrap();
        assert!(is_safe_file_name(&result.file_name));

        let snapshots = list_snapshots_from_store(&store, device_id).await.unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].file_name, result.file_name);
        assert!(snapshots[0].is_current_device);

        let preview = preview_restore_from_store(&paths, &store, &result.file_name, false)
            .await
            .unwrap();
        assert_eq!(preview.device_id, device_id);

        let downloaded = download_snapshot(None, &store, &result.file_name, false, true, None)
            .await
            .unwrap();
        let outcome = snapshot::apply_restore_merge(&paths, &downloaded, false).unwrap();
        assert_eq!(outcome.skipped, preview.profiles.len());

        // Uploading a newer snapshot prunes the older one for this device.
        let mut older_payload = payload.clone();
        older_payload.created_at -= 60_000;
        let older = upload_snapshot(device_id, 1, &store, &older_payload)
            .await
            .unwrap();
        let mut newer_payload = payload.clone();
        newer_payload.created_at += 60_000;
        let newer = upload_snapshot(device_id, 1, &store, &newer_payload)
            .await
            .unwrap();
        assert_eq!(newer.pruned, 1);
        let remaining = store.list().await.unwrap();
        assert_eq!(remaining, vec![newer.file_name.clone()]);
        assert!(!remaining.contains(&older.file_name));

        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn encrypted_snapshot_coexists_and_blocks_plaintext_downgrade() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-backup-e2ee-test-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::resolve(dir.clone()).unwrap();
        let store = MockStore::default();
        let device_id = "devicee2ee01";
        let pass = "correct-horse-battery-staple";

        let payload = export_snapshot(&paths, device_id, "0.4.1").unwrap();
        let plain = upload_snapshot(device_id, 5, &store, &payload)
            .await
            .unwrap();
        assert!(plain.file_name.ends_with(".json"));

        let raw_json = zeroize::Zeroizing::new(snapshot::encode_snapshot(&payload).unwrap());
        let encrypted_bytes =
            super::crypto::encrypt_bytes_async(raw_json, zeroize::Zeroizing::new(pass.to_string()))
                .await
                .unwrap();
        let enc =
            super::upload_snapshot_bytes(device_id, 5, &store, &payload, &encrypted_bytes, true)
                .await
                .unwrap();
        assert!(enc.file_name.ends_with(".vantaenc"));

        let list = list_snapshots_from_store(&store, device_id).await.unwrap();
        assert_eq!(list.len(), 2);
        assert!(list
            .iter()
            .any(|s| s.encrypted && s.file_name == enc.file_name));
        assert!(list
            .iter()
            .any(|s| !s.encrypted && s.file_name == plain.file_name));

        // Encrypted restore succeeds with right passphrase and fails with wrong / missing.
        assert!(download_snapshot(
            None,
            &store,
            &enc.file_name,
            true,
            false,
            Some(zeroize::Zeroizing::new(pass.to_string()))
        )
        .await
        .is_ok());
        assert!(download_snapshot(
            None,
            &store,
            &enc.file_name,
            true,
            false,
            Some(zeroize::Zeroizing::new("wrong-passphrase".to_string()))
        )
        .await
        .is_err());
        assert!(
            download_snapshot(None, &store, &enc.file_name, true, false, None)
                .await
                .is_err()
        );

        // Plaintext restore is blocked when E2EE is enabled unless explicitly allowed.
        assert!(
            download_snapshot(None, &store, &plain.file_name, true, false, None)
                .await
                .is_err()
        );
        assert!(
            download_snapshot(None, &store, &plain.file_name, true, true, None)
                .await
                .is_ok()
        );

        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn rollback_restore_state_syncs_in_memory_composition_and_overrides() {
        use crate::core::models::{OverrideFileV2, Rule, TargetRef, OVERRIDES_VERSION_V2};

        let dir = std::env::temp_dir().join(format!(
            "vanta-backup-rollback-sync-test-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::resolve(dir.clone()).unwrap();
        let core = crate::core::manager::CoreManager::new(paths.clone());

        let old_composition = ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: "prof-old".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        };
        let new_composition = ProfileComposition {
            sources: vec![CompositionSource {
                profile_id: "prof-new".to_string(),
                mode: CompositionSourceMode::Full,
                dialer_proxy: None,
            }],
        };
        let old_overrides = OverrideFileV2 {
            version: OVERRIDES_VERSION_V2,
            policies: vec![],
            rules: vec![Rule {
                id: "rule-old-1".to_string(),
                condition: "DOMAIN-SUFFIX,example.com".to_string(),
                target: TargetRef::Builtin {
                    name: "DIRECT".to_string(),
                },
                modifiers: vec![],
                enabled: true,
                note: None,
            }],
        };
        let safety_payload = SnapshotPayload {
            format: snapshot::SNAPSHOT_FORMAT.to_string(),
            version: snapshot::SNAPSHOT_VERSION,
            created_at: 1_700_000_000_000,
            app_version: "0.4.1".to_string(),
            device_id: "deviceabc123".to_string(),
            profiles: vec![],
            global_overrides: Some(snapshot::SnapshotOverrides::V2(old_overrides.clone())),
            composition: Some(old_composition.clone()),
            remote_sources: None,
            remote_snapshot_files: Vec::new(),
        };

        // Current disk + in-memory state after a partially applied restore.
        {
            let mut settings = core.settings.lock().await;
            settings.set_composition(new_composition);
            crate::core::profile_store::save_settings(&paths, &settings).unwrap();
        }
        crate::core::profile_store::save_global_overrides(&paths, &OverrideFileV2::default())
            .unwrap();
        *core.overrides.lock().await = OverrideFileV2::default();

        let message =
            super::failed_restore_rollback_message(&core, &safety_payload, "boom".to_string())
                .await;
        assert!(message.contains("boom"));

        assert_eq!(core.settings.lock().await.composition, old_composition);
        let persisted_settings = match crate::core::profile_store::load_settings_outcome(&paths) {
            crate::core::storage::LoadOutcome::Ok(value)
            | crate::core::storage::LoadOutcome::Recovered { value, .. } => value,
            other => panic!("expected restored settings, got {other:?}"),
        };
        assert_eq!(persisted_settings.composition, old_composition);
        assert_eq!(*core.overrides.lock().await, old_overrides);
        match crate::core::profile_store::load_global_overrides_disk_outcome(&paths) {
            crate::core::profile_store::OverridesDiskOutcome::V2(value) => {
                assert_eq!(value, old_overrides)
            }
            other => panic!("expected v2 overrides, got {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }
}
