use crate::core::config_engine::{LEAK_GUARD_RULES, LEAK_GUARD_STRICT_RULES};
use crate::core::manager::CoreManager;
use crate::core::models::{LeakProtectionCheck, LeakProtectionState, LeakProtectionStatus};
use crate::core::runtime_dns::RuntimeDnsConfig;
use std::fs;

/// Local, side-effect-free protection state. This never contacts external sites.
pub async fn status(core: &CoreManager) -> LeakProtectionStatus {
    let (enabled, strict, has_bypass_entries) = {
        let settings = core.settings.lock().await;
        (
            settings.leak_protection_enabled,
            settings.leak_protection_strict,
            !settings.bypass_entries.is_empty(),
        )
    };
    if !enabled {
        return evaluate(false, false, false, None, false);
    }
    let core_running = core.status().await.core_running;
    let runtime = fs::read_to_string(&core.paths.runtime_yaml).ok();
    evaluate(
        true,
        strict,
        core_running,
        runtime.as_deref(),
        has_bypass_entries,
    )
}

fn check(id: &str, reported_ok: bool) -> LeakProtectionCheck {
    LeakProtectionCheck {
        id: id.to_string(),
        passed: reported_ok,
    }
}

pub(crate) fn evaluate(
    enabled: bool,
    strict: bool,
    core_running: bool,
    runtime_yaml: Option<&str>,
    has_bypass_entries: bool,
) -> LeakProtectionStatus {
    if !enabled {
        return LeakProtectionStatus {
            enabled: false,
            state: LeakProtectionState::Off,
            checks: Vec::new(),
        };
    }

    let runtime = runtime_yaml.map(RuntimeDnsConfig::parse);
    let runtime = runtime.as_ref().filter(|config| config.runtime_available);

    let tun_ok = runtime.is_some_and(RuntimeDnsConfig::has_safe_tun_guard);
    let dns_ok = runtime.is_some_and(RuntimeDnsConfig::has_safe_dns_guard);
    let strict_route_ok = runtime.is_some_and(|config| config.tun_strict_route);
    let bypass_ok = !has_bypass_entries
        && runtime.is_some_and(|config| config.tun_route_exclude_address.is_empty());
    let rules_ok = runtime.is_some_and(|config| {
        let first_match = config.rules.iter().position(|line| {
            let trimmed = line.trim();
            trimmed.starts_with("MATCH,") || trimmed.starts_with("FINAL,")
        });
        let has_all = |guards: &[&str]| {
            guards.iter().all(|guard| {
                let Some(pos) = config.rules.iter().position(|line| line == guard) else {
                    return false;
                };
                first_match.is_none_or(|match_pos| pos < match_pos)
            })
        };
        has_all(LEAK_GUARD_RULES) && (!strict || has_all(LEAK_GUARD_STRICT_RULES))
    });

    let checks = vec![
        check("core", core_running),
        check("tun", tun_ok),
        check("dns", dns_ok),
        check("rules", rules_ok),
        check("strictRoute", strict_route_ok),
        check("bypass", bypass_ok),
    ];
    let state = if checks.iter().all(|item| item.passed) {
        LeakProtectionState::Active
    } else {
        LeakProtectionState::Degraded
    };

    LeakProtectionStatus {
        enabled: true,
        state,
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::composer::{compose_sources, ComposeOptions, SourceInput};
    use crate::core::config_engine::merge_config_yaml;
    use crate::core::models::{AppSettings, CompositionSourceMode, OverrideFileV2};
    use serde_yaml_ng::Value;

    fn raw_composed() -> crate::core::composer::ComposeOutput {
        compose_sources(
            &[SourceInput {
                profile_id: "p",
                label: "P",
                mode: CompositionSourceMode::Full,
                raw_yaml: "rules:\n  - MATCH,DIRECT\n",
                dialer_proxy: None,
            }],
            &ComposeOptions::default(),
        )
        .unwrap()
    }

    fn protected_runtime() -> String {
        let settings = AppSettings {
            tun_enabled: true,
            leak_protection_enabled: true,
            ..AppSettings::default()
        };
        merge_config_yaml(Some(&raw_composed()), &settings, &OverrideFileV2::default())
            .expect("protected runtime should synthesize")
    }

    #[test]
    fn reports_active_only_when_core_and_runtime_guard_are_both_present() {
        let runtime = protected_runtime();
        let status = evaluate(true, false, true, Some(&runtime), false);
        assert_eq!(status.state, LeakProtectionState::Active);
        assert!(status.checks.iter().all(|check| check.passed));

        let stopped = evaluate(true, false, false, Some(&runtime), false);
        assert_eq!(stopped.state, LeakProtectionState::Degraded);
        assert!(stopped
            .checks
            .iter()
            .any(|check| check.id == "core" && !check.passed));
    }

    #[test]
    fn reports_degraded_when_guard_rules_or_dns_hardening_are_missing() {
        let plain_tun = r#"
tun:
  enable: true
  strict-route: true
  dns-mode: hijack
  dns-hijack:
    - any:53
dns:
  enable: true
  enhanced-mode: fake-ip
  respect-rules: true
  nameserver:
    - https://1.1.1.1/dns-query
rules:
  - MATCH,DIRECT
"#;
        let status = evaluate(true, false, true, Some(plain_tun), false);
        assert_eq!(status.state, LeakProtectionState::Degraded);
        assert!(status
            .checks
            .iter()
            .any(|check| check.id == "rules" && !check.passed));

        let no_runtime = evaluate(true, false, true, None, false);
        assert_eq!(no_runtime.state, LeakProtectionState::Degraded);
        assert!(no_runtime
            .checks
            .iter()
            .any(|check| check.id == "core" && check.passed));
        assert!(no_runtime
            .checks
            .iter()
            .filter(|check| check.id != "core")
            .all(|check| !check.passed));

        let disabled = evaluate(false, false, true, Some(&protected_runtime()), false);
        assert_eq!(disabled.state, LeakProtectionState::Off);
        assert!(!disabled.enabled);
        assert!(disabled.checks.is_empty());
    }

    #[test]
    fn detects_plaintext_nameservers_even_when_guard_rules_exist() {
        let mut runtime: Value =
            serde_yaml_ng::from_str(&protected_runtime()).expect("runtime yaml");
        runtime["dns"]["nameserver"] = serde_yaml_ng::from_str("[223.5.5.5]").unwrap();
        let yaml = serde_yaml_ng::to_string(&runtime).unwrap();
        let status = evaluate(true, false, true, Some(&yaml), false);
        assert_eq!(status.state, LeakProtectionState::Degraded);
        assert!(status
            .checks
            .iter()
            .any(|check| check.id == "dns" && !check.passed));
    }

    #[test]
    fn strict_mode_requires_strict_guard_rules_in_the_runtime() {
        let base_runtime = protected_runtime();
        let missing_strict_rules = evaluate(true, true, true, Some(&base_runtime), false);
        assert_eq!(missing_strict_rules.state, LeakProtectionState::Degraded);
        assert!(missing_strict_rules
            .checks
            .iter()
            .any(|check| check.id == "rules" && !check.passed));

        let settings = AppSettings {
            tun_enabled: true,
            leak_protection_enabled: true,
            leak_protection_strict: true,
            ..AppSettings::default()
        };
        let strict_runtime =
            merge_config_yaml(Some(&raw_composed()), &settings, &OverrideFileV2::default())
                .unwrap();
        let status = evaluate(true, true, true, Some(&strict_runtime), false);
        assert_eq!(status.state, LeakProtectionState::Active);
    }

    #[test]
    fn degrades_when_strict_route_is_disabled_or_bypass_entries_exist() {
        use crate::core::models::BypassEntry;

        let relaxed_settings = AppSettings {
            tun_enabled: true,
            leak_protection_enabled: true,
            tun_strict_route: false,
            ..AppSettings::default()
        };
        let relaxed_runtime = merge_config_yaml(
            Some(&raw_composed()),
            &relaxed_settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let relaxed = evaluate(true, false, true, Some(&relaxed_runtime), false);
        assert_eq!(relaxed.state, LeakProtectionState::Degraded);
        assert!(relaxed
            .checks
            .iter()
            .any(|check| check.id == "strictRoute" && !check.passed));

        let bypass_settings = AppSettings {
            tun_enabled: true,
            leak_protection_enabled: true,
            bypass_entries: vec![BypassEntry::Cidr("100.64.0.0/10".into())],
            ..AppSettings::default()
        };
        let bypass_runtime = merge_config_yaml(
            Some(&raw_composed()),
            &bypass_settings,
            &OverrideFileV2::default(),
        )
        .unwrap();
        let bypass = evaluate(true, false, true, Some(&bypass_runtime), true);
        assert_eq!(bypass.state, LeakProtectionState::Degraded);
        assert!(bypass
            .checks
            .iter()
            .any(|check| check.id == "bypass" && !check.passed));
    }
}
