mod app;
mod leak;
mod mihomo;
mod policy;
mod profile;
mod runtime_status;
mod traffic;
mod ui_state;

pub use crate::core::backup::models::{RestorePreview, RestoreProfilePreview};
pub use app::*;
pub use leak::*;
pub use mihomo::*;
pub use policy::*;
pub use profile::*;
pub use runtime_status::*;
pub use traffic::*;
pub use ui_state::*;

#[cfg(test)]
mod tests {
    use super::{is_encrypted_dns_server, AppSettings, AppSettingsView, UiState, UiStatePatch};

    #[test]
    fn ui_state_defaults_missing_fields() {
        let parsed: UiState =
            serde_json::from_str(r#"{"theme":"dark","sidebarCollapsed":true,"activePage":"logs"}"#)
                .expect("partial ui state should deserialize");

        assert_eq!(parsed.language, "system");
        assert_eq!(parsed.theme, "dark");
    }

    #[test]
    fn ui_state_patch_accepts_supported_languages_only() {
        let mut state = UiState::default();

        state.apply_patch(&UiStatePatch {
            language: Some("en-US".to_string()),
            ..UiStatePatch::default()
        });
        assert_eq!(state.language, "en-US");

        state.apply_patch(&UiStatePatch {
            language: Some("fr-FR".to_string()),
            ..UiStatePatch::default()
        });
        assert_eq!(state.language, "en-US");
    }

    #[test]
    fn encrypted_dns_validation_accepts_h3_and_rejects_plaintext() {
        assert!(is_encrypted_dns_server("https://1.1.1.1/dns-query"));
        assert!(is_encrypted_dns_server("tls://9.9.9.9"));
        assert!(is_encrypted_dns_server("quic://dns.example.com"));
        assert!(is_encrypted_dns_server("h3://dns.example.com/dns-query"));
        assert!(!is_encrypted_dns_server("223.5.5.5"));
        assert!(!is_encrypted_dns_server("udp://223.5.5.5"));
    }

    #[test]
    fn settings_view_omits_controller_secret_and_keeps_field_parity() {
        let settings = AppSettings::default();
        let mut full = serde_json::to_value(&settings).unwrap();
        let view = serde_json::to_value(AppSettingsView::from(&settings)).unwrap();

        let mut full_keys: Vec<String> = full.as_object().unwrap().keys().cloned().collect();
        let mut view_keys: Vec<String> = view.as_object().unwrap().keys().cloned().collect();
        full_keys.sort();
        view_keys.sort();
        full_keys.retain(|key| key != "controllerSecret");
        assert_eq!(full_keys, view_keys);

        full.as_object_mut().unwrap().remove("controllerSecret");
        assert_eq!(full, view);
    }

    #[test]
    fn settings_default_optional_fields() {
        let mut value = serde_json::to_value(AppSettings::default()).expect("serialize settings");
        let object = value.as_object_mut().expect("settings object");
        object.remove("appAutoCheck");
        object.remove("appAutoCheckIntervalHours");
        object.remove("leakProtectionEnabled");
        object.remove("leakProtectionStrict");
        object.remove("traySpeed");
        object.remove("findProcessMode");
        object.remove("coreLogLevel");

        let parsed: AppSettings = serde_json::from_value(value).expect("deserialize settings");
        assert!(parsed.app_auto_check);
        assert_eq!(parsed.app_auto_check_interval_hours, 24);
        assert!(!parsed.leak_protection_enabled);
        assert!(!parsed.leak_protection_strict);
        assert!(!parsed.tray_speed);
        assert_eq!(parsed.find_process_mode, "strict");
        assert_eq!(parsed.core_log_level, "warning");
        assert_eq!(parsed.auto_test_interval_min, 60);
    }

    #[test]
    fn settings_keep_explicit_tray_speed_true() {
        let mut value = serde_json::to_value(AppSettings::default()).expect("serialize settings");
        value["traySpeed"] = serde_json::Value::Bool(true);
        let parsed: AppSettings = serde_json::from_value(value).expect("deserialize settings");
        assert!(parsed.tray_speed);
    }

    #[test]
    fn settings_patch_validates_core_log_level() {
        use super::SettingsPatch;

        let valid = SettingsPatch {
            core_log_level: Some("info".to_string()),
            ..SettingsPatch::default()
        };
        assert!(valid.validate().is_ok());

        let invalid = SettingsPatch {
            core_log_level: Some("trace".to_string()),
            ..SettingsPatch::default()
        };
        assert!(invalid.validate().is_err());

        let mut settings = AppSettings::default();
        settings.apply_patch(&SettingsPatch {
            core_log_level: Some("error".to_string()),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.core_log_level, "error");

        let corrupt = AppSettings {
            core_log_level: "trace".to_string(),
            ..AppSettings::default()
        };
        assert_eq!(corrupt.sanitized().core_log_level, "warning");
    }

    #[test]
    fn settings_patch_validates_find_process_mode() {
        use super::SettingsPatch;

        for mode in ["off", "strict", "always"] {
            let patch = SettingsPatch {
                find_process_mode: Some(mode.to_string()),
                ..SettingsPatch::default()
            };
            assert!(patch.validate().is_ok());
        }

        let invalid = SettingsPatch {
            find_process_mode: Some("sometimes".to_string()),
            ..SettingsPatch::default()
        };
        assert!(invalid.validate().is_err());

        let corrupt = AppSettings {
            find_process_mode: "sometimes".to_string(),
            ..AppSettings::default()
        };
        assert_eq!(corrupt.sanitized().find_process_mode, "strict");
    }

    #[test]
    fn settings_deserializes_legacy_subscription_keys() {
        let mut value = serde_json::to_value(AppSettings::default()).expect("serialize settings");
        let object = value.as_object_mut().expect("settings object");
        object.remove("autoUpdateProfiles");
        object.remove("profileUpdateIntervalHours");
        object.insert(
            "autoUpdateSubscriptions".to_string(),
            serde_json::Value::Bool(false),
        );
        object.insert(
            "subscriptionUpdateIntervalHours".to_string(),
            serde_json::Value::from(24),
        );

        let parsed: AppSettings =
            serde_json::from_value(value).expect("legacy subscription keys should deserialize");
        assert!(!parsed.auto_update_profiles);
        assert_eq!(parsed.profile_update_interval_hours, 24);
    }
}
