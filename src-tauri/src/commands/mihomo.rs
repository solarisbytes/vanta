use super::SharedCore;
use crate::core::controller;
use crate::core::models::{
    DiagnosticEgressIpStage, DnsQueryResponseView, MihomoProxiesView, NetworkDiagnosticsReport,
    OverrideFileV2, ProxyProviderSummaryView, Rule, RuleItemView, RuleProviderSummaryView,
    RuleVerifyReport, TargetRef,
};
use crate::core::policy;
use crate::core::rule_verify;
use std::collections::HashMap;
use tauri::State;

#[tauri::command]
pub async fn get_mihomo_proxies(core: State<'_, SharedCore>) -> Result<MihomoProxiesView, String> {
    controller::fetch_proxies(core.inner()).await
}

#[tauri::command]
pub async fn get_mihomo_rules(core: State<'_, SharedCore>) -> Result<Vec<RuleItemView>, String> {
    controller::fetch_rules(core.inner()).await
}

#[tauri::command]
pub async fn get_mihomo_rule_providers(
    core: State<'_, SharedCore>,
) -> Result<Vec<RuleProviderSummaryView>, String> {
    controller::fetch_rule_providers(core.inner()).await
}

#[tauri::command]
pub async fn get_mihomo_proxy_providers(
    core: State<'_, SharedCore>,
) -> Result<Vec<ProxyProviderSummaryView>, String> {
    controller::fetch_proxy_providers(core.inner()).await
}

#[tauri::command]
pub async fn update_mihomo_proxy_provider(
    core: State<'_, SharedCore>,
    name: String,
) -> Result<(), String> {
    controller::update_proxy_provider(core.inner(), &name).await
}

#[tauri::command]
pub async fn healthcheck_mihomo_proxy_provider(
    core: State<'_, SharedCore>,
    name: String,
) -> Result<(), String> {
    controller::healthcheck_proxy_provider(core.inner(), &name).await
}

#[tauri::command]
pub async fn update_mihomo_rule_provider(
    core: State<'_, SharedCore>,
    name: String,
) -> Result<(), String> {
    controller::update_rule_provider(core.inner(), &name).await
}

#[tauri::command]
pub async fn unfix_mihomo_proxy_group(
    app: tauri::AppHandle,
    core: State<'_, SharedCore>,
    group_name: String,
) -> Result<(), String> {
    controller::unfix_proxy_group(core.inner(), &group_name).await?;
    crate::core::tray::spawn_refresh_tray_proxy_groups(&app);
    Ok(())
}

#[tauri::command]
pub async fn flush_mihomo_fakeip_cache(core: State<'_, SharedCore>) -> Result<(), String> {
    controller::flush_fakeip_cache(core.inner()).await
}

#[tauri::command]
pub async fn query_mihomo_dns(
    core: State<'_, SharedCore>,
    name: String,
    record_type: Option<String>,
) -> Result<DnsQueryResponseView, String> {
    controller::query_dns(core.inner(), &name, record_type.as_deref()).await
}

#[tauri::command]
pub async fn run_network_diagnostics(
    core: State<'_, SharedCore>,
    target: String,
    probe_node: Option<String>,
    skip_dns: Option<bool>,
    skip_rules: Option<bool>,
) -> Result<NetworkDiagnosticsReport, String> {
    crate::core::diagnostics::run_network_diagnostics(
        core.inner(),
        &target,
        probe_node.as_deref(),
        skip_dns.unwrap_or(false),
        skip_rules.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn run_egress_diagnostics(
    core: State<'_, SharedCore>,
) -> Result<DiagnosticEgressIpStage, String> {
    crate::core::diagnostics::run_egress_diagnostics(core.inner()).await
}

#[tauri::command]
pub async fn select_mihomo_proxy(
    app: tauri::AppHandle,
    core: State<'_, SharedCore>,
    group_name: String,
    node_name: String,
) -> Result<(), String> {
    controller::select_proxy(core.inner(), &group_name, &node_name).await?;
    crate::core::tray::spawn_refresh_tray_proxy_groups(&app);
    Ok(())
}

#[tauri::command]
pub async fn test_mihomo_node_delay(
    core: State<'_, SharedCore>,
    node_name: String,
) -> Result<i64, String> {
    let delay = controller::test_node_delay(core.inner(), &node_name).await;
    let settings = core.settings.lock().await.clone();
    let url = crate::core::models::effective_delay_test_url(&settings);
    let sample = if delay > 0 { Some(delay as u32) } else { None };
    let _ = crate::core::node_health::record_samples(
        &core.paths.root,
        "manual",
        &[(node_name, sample)],
        &url,
        chrono::Utc::now().timestamp_millis(),
        crate::core::models::NodeHealthSource::Manual,
    );
    Ok(delay)
}

#[tauri::command]
pub async fn test_mihomo_group_delay(
    app: tauri::AppHandle,
    core: State<'_, SharedCore>,
    group_name: String,
) -> Result<HashMap<String, i64>, String> {
    let leaf_names: std::collections::HashSet<String> = controller::fetch_proxies(core.inner())
        .await
        .map(|view| view.nodes.keys().cloned().collect())
        .unwrap_or_default();
    let delays = controller::test_group_delay(core.inner(), &group_name).await?;
    let settings = core.settings.lock().await.clone();
    let url = crate::core::models::effective_delay_test_url(&settings);
    let samples: Vec<(String, Option<u32>)> = delays
        .iter()
        .filter(|(name, _)| leaf_names.is_empty() || leaf_names.contains(*name))
        .map(|(name, delay)| (name.clone(), (*delay > 0).then_some(*delay as u32)))
        .collect();
    let _ = crate::core::node_health::record_samples(
        &core.paths.root,
        &group_name,
        &samples,
        &url,
        chrono::Utc::now().timestamp_millis(),
        crate::core::models::NodeHealthSource::Group,
    );
    if settings.auto_failover_enabled {
        let _ = crate::core::node_health::maybe_failover_for_group(
            core.inner(),
            &group_name,
            Some(&app),
        )
        .await;
    }
    Ok(delays)
}

#[tauri::command]
pub async fn close_mihomo_connection(
    core: State<'_, SharedCore>,
    id: String,
) -> Result<(), String> {
    controller::close_connection(core.inner(), &id).await
}

#[tauri::command]
pub async fn close_all_mihomo_connections(core: State<'_, SharedCore>) -> Result<(), String> {
    controller::close_all_connections(core.inner()).await
}

#[tauri::command]
pub async fn verify_rule_effect(
    core: State<'_, SharedCore>,
    condition: String,
    target: TargetRef,
    modifiers: Option<Vec<String>>,
    probe_host: Option<String>,
    close_existing: Option<bool>,
) -> Result<RuleVerifyReport, String> {
    let settings = core.settings.lock().await.clone();
    let current = core.overrides.lock().await.clone();
    let composed = core.compose_current_with_overrides(&settings, &current, false)?;
    let draft = OverrideFileV2 {
        version: current.version,
        policies: current.policies.clone(),
        rules: vec![Rule {
            id: "rule-probe000".to_string(),
            condition,
            target,
            modifiers: modifiers.unwrap_or_default(),
            enabled: true,
            note: None,
        }],
    };
    let compiled = policy::compile_validated_with_info_node_filter(
        composed.as_ref().map(|output| &output.topology),
        &draft,
        settings.filter_info_nodes,
    )?;
    let line = compiled
        .compiled_rules
        .first()
        .map(|rule| rule.line.clone())
        .ok_or_else(|| crate::t!("commands.ruleNotCompilable"))?;
    rule_verify::verify_rule_effect(
        core.inner(),
        &line,
        probe_host.as_deref(),
        close_existing.unwrap_or(true),
    )
    .await
}
