use crate::core::manager::CoreManager;
use crate::core::models::TargetRef;
use crate::core::sources::diagnostics::{localize_all, message_for};
use crate::core::sources::store::{save_sources, stage_delete_source};
use crate::core::sources::update::{
    mark_source_error, prepare_update, preview_manifest, update_source_in_file,
};
use crate::core::sources::{
    self, compile, source_to_view, RemotePackPreview, RemoteSource, RemoteSourceView, SourcesFile,
};
use crate::t;
use chrono::Utc;
use std::collections::{BTreeMap, HashSet};
use tauri::{AppHandle, Emitter, State};

type SharedCore = std::sync::Arc<CoreManager>;

fn diag_error(diags: &[crate::core::models::Diagnostic]) -> String {
    let localized = localize_all(diags);
    if localized.is_empty() {
        "remote rule pack operation failed".to_string()
    } else {
        localized
            .into_iter()
            .map(|diag| diag.message)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

fn emit_sources_changed(app: &AppHandle, core: &CoreManager, sources: &SourcesFile) {
    let views = build_views(core, sources);
    let _ = app.emit("remote-sources-changed", &views);
}

fn build_views(core: &CoreManager, sources: &SourcesFile) -> Vec<RemoteSourceView> {
    let settings = core
        .settings
        .try_lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let overrides = core
        .overrides
        .try_lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let composed = core
        .compose_current_with_overrides(&settings, &overrides, false)
        .ok()
        .flatten();
    let output = compile::compile_remote_sources(
        &core.paths,
        sources,
        composed.as_ref().map(|item| &item.topology),
        &overrides.policies,
        &[],
        &HashSet::new(),
        settings.filter_info_nodes,
    );
    sources
        .sources
        .iter()
        .map(|source| {
            let mut view = source_to_view(source);
            view.diagnostics = localize_all(
                &output
                    .diagnostics
                    .iter()
                    .filter(|diag| {
                        diag.owner.id == source.id
                            || diag.owner.id.starts_with(&format!("{}/", source.id))
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            view
        })
        .collect()
}

async fn current_topology(
    core: &CoreManager,
) -> Result<Option<crate::core::composer::ComposedTopology>, String> {
    let settings = core.settings.lock().await.clone();
    let overrides = core.overrides.lock().await.clone();
    let composed = core.compose_current_with_overrides(&settings, &overrides, false)?;
    Ok(composed.map(|output| output.topology))
}

async fn validate_bindings(
    core: &CoreManager,
    bindings: &BTreeMap<String, TargetRef>,
    slot_ids: &[String],
) -> Result<(), String> {
    let topology = current_topology(core).await?;
    let policies = core.overrides.lock().await.policies.clone();
    let exclude_info_nodes = core.settings.lock().await.filter_info_nodes;
    compile::validate_bindings_for_slots(
        topology.as_ref(),
        &policies,
        bindings,
        slot_ids,
        exclude_info_nodes,
    )
    .map_err(|diag| message_for(&diag.code, &diag.params))
}

async fn persist_source_error(
    app: &AppHandle,
    core: &CoreManager,
    source_id: &str,
    diags: &[crate::core::models::Diagnostic],
) -> Result<(), String> {
    if core
        .sources_read_only
        .load(std::sync::atomic::Ordering::Acquire)
    {
        return Err("sources.json uses an unsupported newer version".to_string());
    }
    let _apply = core.settings_apply_lock.lock().await;
    let _state = core.state_lock.lock().await;
    let mut next = core.sources.lock().await.clone();
    let Some(source) = next.sources.iter_mut().find(|item| item.id == source_id) else {
        return Ok(());
    };
    if diags.is_empty() {
        source.status = sources::SourceStatus::Error;
        source.last_error = Some(sources::SourceError {
            code: "remote-fetch-failed".to_string(),
            message: "remote update failed".to_string(),
            at: Utc::now().timestamp_millis(),
        });
        source.last_checked_at = Some(Utc::now().timestamp_millis());
    } else {
        mark_source_error(source, diags);
    }
    save_sources(&core.paths, &next)?;
    *core.sources.lock().await = next.clone();
    emit_sources_changed(app, core, &next);
    Ok(())
}

#[tauri::command]
pub async fn list_remote_sources(
    core: State<'_, SharedCore>,
) -> Result<Vec<RemoteSourceView>, String> {
    let sources = core.sources.lock().await.clone();
    Ok(build_views(core.inner(), &sources))
}

#[tauri::command]
pub async fn preview_remote_pack(url: String) -> Result<RemotePackPreview, String> {
    preview_manifest(&url)
        .await
        .map_err(|diags| diag_error(&diags))
}

#[tauri::command]
pub async fn preview_remote_source_update(
    core: State<'_, SharedCore>,
    id: String,
) -> Result<RemotePackPreview, String> {
    let url = core
        .sources
        .lock()
        .await
        .sources
        .iter()
        .find(|source| source.id == id)
        .map(|source| source.manifest_url.clone())
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))?;
    preview_manifest(&url)
        .await
        .map_err(|diags| diag_error(&diags))
}

#[tauri::command]
pub async fn add_remote_source(
    app: AppHandle,
    core: State<'_, SharedCore>,
    url: String,
    name: Option<String>,
    bindings: BTreeMap<String, TargetRef>,
    priority: Option<u32>,
) -> Result<RemoteSourceView, String> {
    if core
        .sources_read_only
        .load(std::sync::atomic::Ordering::Acquire)
    {
        return Err("sources.json uses an unsupported newer version".to_string());
    }
    let previous_sources = core.sources.lock().await.clone();
    let prepared = prepare_update(
        &core.paths,
        None,
        &url,
        Some(&bindings),
        name.as_deref(),
        priority,
    )
    .await
    .map_err(|diags| diag_error(&diags))?;
    let slot_ids: Vec<String> = prepared.slots.iter().map(|slot| slot.id.clone()).collect();
    if let Err(err) = validate_bindings(core.inner(), &prepared.bindings, &slot_ids).await {
        prepared.cleanup();
        return Err(err);
    }
    let staging_dir = prepared.staging_dir.clone();
    let staged_files: Vec<(std::path::PathBuf, String)> = prepared
        .staged_files
        .iter()
        .map(|file| (file.staged_path.clone(), file.rel_path.clone()))
        .collect();
    let source = prepared.into_source();
    let inserted_id = source.id.clone();
    let mut next = previous_sources.clone();
    if let Err(err) = update_source_in_file(&mut next, source) {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(err);
    }
    if let Err(err) = core
        .apply_sources_file_transaction(
            &app,
            &previous_sources,
            next.clone(),
            staged_files,
            Vec::new(),
            Vec::new(),
        )
        .await
    {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(err);
    }
    emit_sources_changed(&app, core.inner(), &next);
    let views = build_views(core.inner(), &next);
    Ok(views
        .into_iter()
        .find(|view| view.id == inserted_id)
        .or_else(|| next.sources.last().map(source_to_view))
        .expect("source inserted before transaction"))
}

pub async fn update_remote_source_inner(
    app: &AppHandle,
    core: &CoreManager,
    id: &str,
    bindings: Option<BTreeMap<String, TargetRef>>,
) -> Result<RemoteSourceView, String> {
    if core
        .sources_read_only
        .load(std::sync::atomic::Ordering::Acquire)
    {
        return Err("sources.json uses an unsupported newer version".to_string());
    }
    let base_sources = core.sources.lock().await.clone();
    let existing = base_sources
        .sources
        .iter()
        .find(|source| source.id == id)
        .cloned()
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))?;
    let prepared = match prepare_update(
        &core.paths,
        Some(&existing),
        &existing.manifest_url,
        bindings.as_ref(),
        None,
        None,
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(diags) => {
            let _ = persist_source_error(app, core, id, &diags).await;
            return Err(diag_error(&diags));
        }
    };
    let slot_ids: Vec<String> = prepared.slots.iter().map(|slot| slot.id.clone()).collect();
    if let Err(err) = validate_bindings(core, &prepared.bindings, &slot_ids).await {
        prepared.cleanup();
        let _ = persist_source_error(app, core, id, &[]).await;
        return Err(err);
    }
    let staging_dir = prepared.staging_dir.clone();
    let changed = prepared.changed;
    let staged_files: Vec<(std::path::PathBuf, String)> = prepared
        .staged_files
        .iter()
        .map(|file| (file.staged_path.clone(), file.rel_path.clone()))
        .collect();
    let source = prepared.into_source();
    let mut next = base_sources.clone();
    update_source_in_file(&mut next, source)?;
    if !changed {
        let _ = std::fs::remove_dir_all(&staging_dir);
        let _apply = core.settings_apply_lock.lock().await;
        let _state = core.state_lock.lock().await;
        if *core.sources.lock().await != base_sources {
            return Err(t!("commands.remoteSourcesChanged"));
        }
        save_sources(&core.paths, &next)?;
        *core.sources.lock().await = next.clone();
        emit_sources_changed(app, core, &next);
        return build_views(core, &next)
            .into_iter()
            .find(|view| view.id == id)
            .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id));
    }
    if let Err(err) = core
        .apply_sources_file_transaction(
            app,
            &base_sources,
            next.clone(),
            staged_files,
            Vec::new(),
            vec![id.to_string()],
        )
        .await
    {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(err);
    }
    emit_sources_changed(app, core, &next);
    build_views(core, &next)
        .into_iter()
        .find(|view| view.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))
}

#[tauri::command]
pub async fn update_remote_source(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    bindings: Option<BTreeMap<String, TargetRef>>,
) -> Result<RemoteSourceView, String> {
    update_remote_source_inner(&app, core.inner(), &id, bindings).await
}

#[tauri::command]
pub async fn set_remote_source_bindings(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    bindings: BTreeMap<String, TargetRef>,
) -> Result<RemoteSourceView, String> {
    let base_sources = core.sources.lock().await.clone();
    let mut next = base_sources.clone();
    let source = next
        .sources
        .iter_mut()
        .find(|source| source.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))?;
    let valid_slots: HashSet<&str> = source.slots.iter().map(|slot| slot.id.as_str()).collect();
    if bindings
        .keys()
        .any(|key| !valid_slots.contains(key.as_str()))
    {
        return Err("binding references an unknown slot".to_string());
    }
    let slot_ids: Vec<String> = source.slots.iter().map(|slot| slot.id.clone()).collect();
    if let Some(missing) = slot_ids.iter().find(|slot| !bindings.contains_key(*slot)) {
        return Err(message_for(
            sources::diagnostics::REMOTE_UNBOUND_SLOT,
            &BTreeMap::from([("slots".to_string(), missing.clone())]),
        ));
    }
    validate_bindings(core.inner(), &bindings, &slot_ids).await?;
    source.bindings = bindings;
    core.apply_sources_file_transaction(
        &app,
        &base_sources,
        next.clone(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .await?;
    emit_sources_changed(&app, core.inner(), &next);
    build_views(core.inner(), &next)
        .into_iter()
        .find(|view| view.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))
}

async fn mutate_source(
    app: &AppHandle,
    core: &CoreManager,
    id: &str,
    mutate: impl FnOnce(&mut RemoteSource),
) -> Result<SourcesFile, String> {
    let base_sources = core.sources.lock().await.clone();
    let mut next = base_sources.clone();
    let source = next
        .sources
        .iter_mut()
        .find(|source| source.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))?;
    mutate(source);
    core.apply_sources_file_transaction(
        app,
        &base_sources,
        next.clone(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .await?;
    emit_sources_changed(app, core, &next);
    Ok(next)
}

#[tauri::command]
pub async fn set_remote_source_enabled(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    enabled: bool,
) -> Result<RemoteSourceView, String> {
    let next = mutate_source(&app, core.inner(), &id, |source| {
        source.enabled = enabled;
    })
    .await?;
    build_views(core.inner(), &next)
        .into_iter()
        .find(|view| view.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))
}

#[tauri::command]
pub async fn set_remote_set_enabled(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    set_id: String,
    enabled: bool,
) -> Result<RemoteSourceView, String> {
    let next = mutate_source(&app, core.inner(), &id, |source| {
        source.set_enabled.insert(set_id.clone(), enabled);
        if let Some(set) = source.sets.iter_mut().find(|set| set.id == set_id) {
            set.enabled = enabled;
        }
    })
    .await?;
    build_views(core.inner(), &next)
        .into_iter()
        .find(|view| view.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))
}

#[tauri::command]
pub async fn set_remote_source_priority(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
    priority: u32,
) -> Result<RemoteSourceView, String> {
    let next = mutate_source(&app, core.inner(), &id, |source| {
        source.priority = priority;
    })
    .await?;
    build_views(core.inner(), &next)
        .into_iter()
        .find(|view| view.id == id)
        .ok_or_else(|| t!("commands.remoteSourceNotFound", id = id))
}

#[tauri::command]
pub async fn remove_remote_source(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<(), String> {
    if core
        .sources_read_only
        .load(std::sync::atomic::Ordering::Acquire)
    {
        return Err("sources.json uses an unsupported newer version".to_string());
    }
    let base_sources = core.sources.lock().await.clone();
    let mut next = base_sources.clone();
    if !next.sources.iter().any(|source| source.id == id) {
        return Err(t!("commands.remoteSourceNotFound", id = id));
    }
    next.sources.retain(|source| source.id != id);
    let trash = stage_delete_source(&core.paths, &id)?;
    let deleted = trash
        .map(|path| vec![(id.clone(), path)])
        .unwrap_or_default();
    if let Err(err) = core
        .apply_sources_file_transaction(
            &app,
            &base_sources,
            next.clone(),
            Vec::new(),
            deleted,
            Vec::new(),
        )
        .await
    {
        return Err(err);
    }
    emit_sources_changed(&app, core.inner(), &next);
    Ok(())
}
