use super::SharedCore;
use crate::core::controller;
use crate::core::models::{
    MihomoProxiesView, OverrideFileV2, Rule, RuleItemView, RuleProviderSummaryView,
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
pub async fn select_mihomo_proxy(
    core: State<'_, SharedCore>,
    group_name: String,
    node_name: String,
) -> Result<(), String> {
    controller::select_proxy(core.inner(), &group_name, &node_name).await
}

#[tauri::command]
pub async fn test_mihomo_node_delay(
    core: State<'_, SharedCore>,
    node_name: String,
) -> Result<i64, String> {
    Ok(controller::test_node_delay(core.inner(), &node_name).await)
}

#[tauri::command]
pub async fn test_mihomo_group_delay(
    core: State<'_, SharedCore>,
    group_name: String,
) -> Result<HashMap<String, i64>, String> {
    controller::test_group_delay(core.inner(), &group_name).await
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
    let composed = core.compose_current(&settings)?;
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
    let compiled =
        policy::compile_validated(composed.as_ref().map(|output| &output.topology), &draft)?;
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
