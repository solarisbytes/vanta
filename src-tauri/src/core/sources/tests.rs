use super::compile::compile_remote_sources;
use super::diagnostics::{
    REMOTE_BEHAVIOR_MISMATCH, REMOTE_SCHEMA_UNSUPPORTED, REMOTE_UNBOUND_SLOT,
    REMOTE_UNSUPPORTED_RULE_TYPE,
};
use super::manifest::parse_manifest;
use super::parse::validate_set_content;
use super::store::{sanitize_loaded_sources, verify_snapshot};
use super::*;
use crate::core::composer::ComposedTopology;
use crate::core::config_engine::merge_config_yaml_with_sources;
use crate::core::models::{
    AppSettings, Egress, NodeRef, OverrideFileV2, Policy, Rule, Scheduler, TargetRef,
    OVERRIDES_VERSION_V2,
};
use crate::core::paths::AppPaths;
use std::collections::{BTreeMap, HashSet};

fn temp_paths(tag: &str) -> (AppPaths, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "vanta-sources-{tag}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let paths = AppPaths::resolve(root.clone()).unwrap();
    (paths, root)
}

fn write_snapshot(paths: &AppPaths, source_id: &str, set_id: &str, body: &str) -> SnapshotMeta {
    let bytes = body.as_bytes();
    let sha = sha256_hex(bytes);
    let rel = snapshot_rel_path(source_id, set_id, &sha, RuleFormat::Yaml);
    let abs = paths.root.join(&rel);
    std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
    std::fs::write(&abs, bytes).unwrap();
    SnapshotMeta {
        sha256: sha,
        path: rel,
        bytes: bytes.len() as u64,
        fetched_at: 1,
    }
}

fn sample_source(paths: &AppPaths, set_enabled: bool) -> RemoteSource {
    let source_id = "src-aaaaaaaaaaaa".to_string();
    let snapshot = write_snapshot(
        paths,
        &source_id,
        "youtube",
        "payload:\n  - 'DOMAIN-SUFFIX,youtube.com'\n",
    );
    RemoteSource {
        id: source_id,
        name: "Test".to_string(),
        manifest_url: "https://example.com/manifest.yaml".to_string(),
        enabled: true,
        priority: 0,
        bindings: BTreeMap::from([("proxy".to_string(), TargetRef::MainGroup)]),
        slots: vec![RemoteSlot {
            id: "proxy".to_string(),
            name: Some("代理".to_string()),
        }],
        set_enabled: BTreeMap::new(),
        last_manifest: None,
        sets: vec![RemoteSet {
            id: "youtube".to_string(),
            name: Some("YouTube".to_string()),
            behavior: RuleBehavior::Classical,
            format: RuleFormat::Yaml,
            url: "https://example.com/youtube.yaml".to_string(),
            intent: "proxy".to_string(),
            interval_hours: None,
            pinned_sha256: None,
            enabled: set_enabled,
            snapshot: Some(snapshot),
            previous: None,
            entry_count: Some(1),
            etag: None,
            last_modified: None,
        }],
        status: SourceStatus::Ok,
        last_error: None,
        last_checked_at: None,
        last_success_at: None,
    }
}

#[test]
fn manifest_rejects_unknown_fields_bad_schema_and_classical_mrs() {
    let base = r#"
schema: 1
name: Demo
slots:
  - id: proxy
sets:
  - id: youtube
    behavior: classical
    format: yaml
    url: https://example.com/youtube.yaml
    intent: proxy
"#;
    let parsed = parse_manifest(base.as_bytes()).unwrap();
    assert_eq!(parsed.name, "Demo");
    assert_eq!(parsed.sets.len(), 1);

    let unknown = format!("{base}\nextra: true\n");
    assert_eq!(
        parse_manifest(unknown.as_bytes()).unwrap_err().code,
        REMOTE_SCHEMA_UNSUPPORTED
    );
    let bad_schema = base.replace("schema: 1", "schema: 2");
    assert_eq!(
        parse_manifest(bad_schema.as_bytes()).unwrap_err().code,
        REMOTE_SCHEMA_UNSUPPORTED
    );
    let classical_mrs = base.replace("format: yaml", "format: mrs");
    assert_eq!(
        parse_manifest(classical_mrs.as_bytes()).unwrap_err().code,
        REMOTE_SCHEMA_UNSUPPORTED
    );
}

#[test]
fn set_parser_rejects_ip_literal_geo_rules_and_html_mrs() {
    let domain_ip =
        validate_set_content(RuleFormat::Text, RuleBehavior::Domain, b"192.168.1.1\n").unwrap_err();
    assert_eq!(domain_ip.code, REMOTE_BEHAVIOR_MISMATCH);

    let geo = validate_set_content(
        RuleFormat::Text,
        RuleBehavior::Classical,
        b"GEOIP,CN,DIRECT\n",
    )
    .unwrap_err();
    assert_eq!(geo.code, REMOTE_UNSUPPORTED_RULE_TYPE);

    let rule_set = validate_set_content(
        RuleFormat::Text,
        RuleBehavior::Classical,
        b"RULE-SET,local,DIRECT\n",
    )
    .unwrap_err();
    assert_eq!(rule_set.code, REMOTE_UNSUPPORTED_RULE_TYPE);

    let html_mrs = validate_set_content(RuleFormat::Mrs, RuleBehavior::Domain, b"<!DOCTYPE html>")
        .unwrap_err();
    assert_eq!(html_mrs.code, REMOTE_BEHAVIOR_MISMATCH);

    let valid = validate_set_content(
        RuleFormat::Text,
        RuleBehavior::Ipcidr,
        b"10.0.0.1/8\n2001:db8::1/32\n",
    )
    .unwrap();
    assert_eq!(valid.entry_count, Some(2));
}

#[test]
fn snapshot_path_and_tamper_detection() {
    let (paths, root) = temp_paths("snapshot");
    let source = sample_source(&paths, true);
    let set = &source.sets[0];
    let meta = set.snapshot.as_ref().unwrap();
    verify_snapshot(&paths, &source.id, set, meta).unwrap();

    let abs = paths.root.join(&meta.path);
    std::fs::write(&abs, "tampered").unwrap();
    assert!(verify_snapshot(&paths, &source.id, set, meta).is_err());

    let mut file = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    let sanitized = sanitize_loaded_sources(&paths, std::mem::take(&mut file));
    assert_eq!(sanitized.sources[0].status, SourceStatus::Error);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn compile_generates_snapshot_provider_path_and_keeps_remote_before_match() {
    let (paths, root) = temp_paths("compile");
    let source = sample_source(&paths, true);
    let sources = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    let overrides = OverrideFileV2 {
        version: OVERRIDES_VERSION_V2,
        policies: vec![],
        rules: vec![Rule {
            id: "rule-local0001".to_string(),
            condition: "MATCH".to_string(),
            target: TargetRef::Builtin {
                name: "DIRECT".to_string(),
            },
            modifiers: vec![],
            enabled: true,
            note: None,
        }],
    };
    let output = compile_remote_sources(&paths, &sources, None, &[], &[], &HashSet::new(), true);
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.providers.len(), 1);
    let (name, provider) = &output.providers[0];
    assert!(crate::core::config_engine::is_safe_provider_name(name));
    let path = provider
        .get(serde_yaml_ng::Value::from("path"))
        .and_then(serde_yaml_ng::Value::as_str)
        .unwrap();
    assert!(path.starts_with("sources/src-aaaaaaaaaaaa/youtube/"));
    assert!(crate::core::config_engine::is_remote_snapshot_provider_path(path));

    let merged =
        merge_config_yaml_with_sources(None, &AppSettings::default(), &overrides, &sources, &paths)
            .unwrap();
    let root_yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(&merged).unwrap();
    let rules: Vec<&str> = root_yaml["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(serde_yaml_ng::Value::as_str)
        .collect();
    let remote_index = rules
        .iter()
        .position(|line| line.starts_with("RULE-SET,vanta-remote-"))
        .expect("remote rule present");
    let match_index = rules
        .iter()
        .position(|line| *line == "MATCH,DIRECT")
        .unwrap();
    assert!(remote_index < match_index, "rules: {rules:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn missing_snapshot_is_reported_and_source_is_skipped_without_partial_rules() {
    let (paths, root) = temp_paths("missing");
    let mut source = sample_source(&paths, true);
    source.sets[0].snapshot.as_mut().unwrap().sha256 = "0".repeat(64);
    let sources = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    let output = compile_remote_sources(&paths, &sources, None, &[], &[], &HashSet::new(), true);
    assert!(output.has_errors());
    assert!(output.rules.is_empty());
    assert!(output.providers.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn missing_binding_is_reported() {
    let (paths, root) = temp_paths("binding");
    let mut source = sample_source(&paths, true);
    source.bindings.clear();
    let sources = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    let output = compile_remote_sources(&paths, &sources, None, &[], &[], &HashSet::new(), true);
    assert!(output.has_errors());
    assert!(output
        .diagnostics
        .iter()
        .any(|diag| diag.code == REMOTE_UNBOUND_SLOT));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cloud_snapshot_exports_user_config_without_snapshots_and_restore_skips_safely() {
    let (paths, root) = temp_paths("cloud-export");
    let source = sample_source(&paths, true);
    let file = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    crate::core::sources::store::save_sources(&paths, &file).unwrap();
    let payload = crate::core::snapshot::export_snapshot(&paths, "deviceabc123", "0.7.0").unwrap();
    assert!(payload.remote_sources.is_some());
    assert!(payload.remote_snapshot_files.is_empty());

    let encoded = crate::core::snapshot::encode_snapshot(&payload).unwrap();
    let decoded = crate::core::snapshot::decode_snapshot(&encoded).unwrap();
    assert_eq!(decoded.remote_sources.as_ref().unwrap().sources.len(), 1);

    let (restored_paths, restored_root) = temp_paths("cloud-restore");
    crate::core::snapshot::apply_remote_sources_snapshot(&restored_paths, &decoded, true).unwrap();
    let restored = crate::core::sources::store::load_sources_raw(&restored_paths).unwrap();
    assert_eq!(restored.sources.len(), 1);
    assert!(restored.sources[0].sets.is_empty());
    let output = compile_remote_sources(
        &restored_paths,
        &restored,
        None,
        &[],
        &[],
        &HashSet::new(),
        true,
    );
    assert!(!output.has_errors());
    assert!(output.rules.is_empty());
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(restored_root);
}

#[test]
fn local_safety_backup_includes_snapshots_and_restores_them() {
    let (paths, root) = temp_paths("local-backup");
    let source = sample_source(&paths, true);
    let file = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source.clone()],
    };
    crate::core::sources::store::save_sources(&paths, &file).unwrap();
    let payload = crate::core::snapshot::export_snapshot(&paths, "deviceabc123", "0.7.0").unwrap();
    let name = crate::core::snapshot::write_local_safety_backup(&paths, &payload).unwrap();
    let backed_up = crate::core::snapshot::read_local_safety_backup(&paths, &name).unwrap();
    assert_eq!(backed_up.remote_snapshot_files.len(), 1);

    let (restored_paths, restored_root) = temp_paths("local-restore");
    crate::core::snapshot::apply_full_snapshot(&restored_paths, &backed_up).unwrap();
    let meta = source.sets[0].snapshot.as_ref().unwrap();
    assert!(restored_paths.root.join(&meta.path).is_file());
    let restored = crate::core::sources::store::load_sources_raw(&restored_paths).unwrap();
    assert_eq!(restored.sources.len(), 1);
    assert_eq!(restored.sources[0].sets.len(), 1);
    assert!(verify_snapshot(
        &restored_paths,
        &restored.sources[0].id,
        &restored.sources[0].sets[0],
        restored.sources[0].sets[0].snapshot.as_ref().unwrap()
    )
    .is_ok());
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(restored_root);
}

#[test]
fn remote_alert_dedup_survives_profile_prune_and_fires_once() {
    use crate::core::alerts::{
        evaluate_profile_alerts, evaluate_remote_source_alerts, AlertStateFile,
    };
    let (paths, root) = temp_paths("alerts");
    let mut source = sample_source(&paths, true);
    source.status = SourceStatus::Error;
    source.last_error = Some(SourceError {
        code: "remote-fetch-failed".to_string(),
        message: "boom".to_string(),
        at: 1,
    });
    let sources = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    let mut state = AlertStateFile::default();
    let first = evaluate_remote_source_alerts(&sources, &mut state, 100);
    assert_eq!(first.len(), 1);
    assert!(state
        .sent
        .contains_key("remote:src-aaaaaaaaaaaa:remote-fetch-failed"));

    let _ = evaluate_profile_alerts(&[], &mut state, 200);
    assert!(state
        .sent
        .contains_key("remote:src-aaaaaaaaaaaa:remote-fetch-failed"));
    let second = evaluate_remote_source_alerts(&sources, &mut state, 300);
    assert!(second.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn root_sanitizer_accepts_only_remote_snapshot_file_providers() {
    let sha = "a".repeat(64);
    let base = format!(
        "external-controller: 127.0.0.1:9097\nsecret: test-secret\nexternal-controller-cors:\n  allow-origins:\n    - http://vanta.invalid\n  allow-private-network: false\nrules:\n  - MATCH,DIRECT\n"
    );
    let valid = format!(
        "{base}rule-providers:\n  vanta-remote-src-aaaaaaaaaaaa__youtube:\n    type: file\n    behavior: classical\n    format: yaml\n    path: sources/src-aaaaaaaaaaaa/youtube/{sha}.yaml\n"
    );
    assert!(crate::core::config_engine::sanitize_runtime_yaml(&valid).is_ok());

    let outside = format!(
        "{base}rule-providers:\n  vanta-remote-src-aaaaaaaaaaaa__youtube:\n    type: file\n    behavior: classical\n    format: yaml\n    path: rules/youtube.yaml\n"
    );
    assert!(crate::core::config_engine::sanitize_runtime_yaml(&outside).is_err());

    let proxy_file = format!(
        "{base}proxy-providers:\n  vanta-remote-src-aaaaaaaaaaaa__youtube:\n    type: file\n    path: sources/src-aaaaaaaaaaaa/youtube/{sha}.yaml\n"
    );
    assert!(crate::core::config_engine::sanitize_runtime_yaml(&proxy_file).is_err());
}

fn test_policy(id: &str, name: &str, enabled: bool) -> Policy {
    Policy {
        id: id.to_string(),
        name: name.to_string(),
        enabled,
        egress: Egress::Manual {
            nodes: vec![NodeRef::Node {
                name: "US-01".to_string(),
            }],
        },
        scheduler: Scheduler::Select,
        merged_groups: Vec::new(),
        matched_rules: Vec::new(),
        placements: Vec::new(),
    }
}

#[test]
fn validate_bindings_resolves_enabled_policy_and_rejects_disabled_policy() {
    let bindings = BTreeMap::from([(
        "proxy".to_string(),
        TargetRef::Policy {
            id: "pol-ai12345678".to_string(),
        },
    )]);
    let slots = vec!["proxy".to_string()];
    let mut topology = ComposedTopology::from_base_yaml();
    topology.static_nodes.push("US-01".to_string());
    let enabled = vec![test_policy("pol-ai12345678", "AI 专用", true)];
    assert!(super::compile::validate_bindings_for_slots(
        Some(&topology),
        &enabled,
        &bindings,
        &slots,
        true,
    )
    .is_ok());

    let disabled = vec![test_policy("pol-ai12345678", "AI 专用", false)];
    let issue = super::compile::validate_bindings_for_slots(
        Some(&topology),
        &disabled,
        &bindings,
        &slots,
        true,
    )
    .expect_err("disabled policy target must be rejected");
    assert_eq!(issue.code, super::diagnostics::REMOTE_DANGLING_TARGET);
}

#[test]
fn update_bindings_drop_keys_removed_from_manifest() {
    let (paths, root) = temp_paths("bindings-cleanup");
    let mut existing = sample_source(&paths, true);
    existing.bindings.insert(
        "direct".to_string(),
        TargetRef::Builtin {
            name: "DIRECT".to_string(),
        },
    );
    let manifest = parse_manifest(
        b"schema: 1\nname: Test\nslots:\n  - id: proxy\nsets:\n  - id: youtube\n    behavior: classical\n    format: yaml\n    url: https://example.com/youtube.yaml\n    intent: proxy\n",
    )
    .unwrap();
    let bindings = super::update::slot_bindings(&manifest, Some(&existing), None).unwrap();
    assert_eq!(
        bindings.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["proxy"]
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn compile_resolves_enabled_policy_binding_target() {
    let (paths, root) = temp_paths("policy-target");
    let mut source = sample_source(&paths, true);
    source.bindings.insert(
        "proxy".to_string(),
        TargetRef::Policy {
            id: "pol-ai12345678".to_string(),
        },
    );
    let mut topology = ComposedTopology::from_base_yaml();
    topology.static_nodes.push("US-01".to_string());
    let policies = vec![test_policy("pol-ai12345678", "AI 专用", true)];
    let sources = SourcesFile {
        version: SOURCES_VERSION,
        sources: vec![source],
    };
    let output = compile_remote_sources(
        &paths,
        &sources,
        Some(&topology),
        &policies,
        &[],
        &HashSet::new(),
        true,
    );
    assert!(!output.has_errors());
    assert!(output.rules.iter().any(|rule| rule.ends_with(",AI 专用")));
    let _ = std::fs::remove_dir_all(root);
}
