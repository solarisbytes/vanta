use crate::core::models::{CompositionSource, CompositionSourceMode, ProfileComposition};
use crate::t;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMeta {
    pub app_name: String,
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub mihomo_bundled: bool,
    pub mihomo_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub mixed_port: u16,
    pub allow_lan: bool,
    /// 允许内核通过 IPv6 解析与连接
    #[serde(default)]
    pub ipv6: bool,
    pub mode: String,
    /// Whether Vanta keeps the OS system proxy pointed at its mixed port.
    #[serde(default)]
    pub system_proxy: bool,
    pub tun_enabled: bool,
    /// 自动防泄露保护：开启后强制启用 TUN，并注入防泄露规则与 DNS 加固。
    #[serde(default)]
    pub leak_protection_enabled: bool,
    /// 严格模式：额外拒绝 WebRTC 常用 STUN/TURN 端口，可能影响网页音视频。
    #[serde(default)]
    pub leak_protection_strict: bool,
    pub controller_port: u16,
    pub controller_secret: String,
    pub bypass_list: String,
    pub autostart: bool,
    pub silent_start: bool,
    /// 在托盘/菜单栏图标上显示实时上下行速率
    #[serde(default = "default_true")]
    pub tray_speed: bool,
    /// 进程识别模式（Mihomo `find-process-mode`）：`off` / `strict`（默认）/ `always`
    #[serde(default = "default_find_process_mode")]
    pub find_process_mode: String,
    pub active_profile_id: Option<String>,
    /// Multi-subscription composition recipe; index 0 is highest priority.
    #[serde(default)]
    pub composition: ProfileComposition,
    /// 启动内核后自动测速一次
    #[serde(default = "default_true")]
    pub auto_test_on_startup: bool,
    /// 进入代理页时自动测速（前端节流）
    #[serde(default = "default_true")]
    pub auto_test_on_enter: bool,
    /// 定时测速间隔（分钟，0 = 关闭）
    #[serde(default = "default_auto_test_interval")]
    pub auto_test_interval_min: u32,
    /// 后台定时更新远程订阅
    #[serde(default = "default_true")]
    pub auto_update_subscriptions: bool,
    /// 订阅更新间隔（小时，0 = 关闭）
    #[serde(default = "default_subscription_update_interval")]
    pub subscription_update_interval_hours: u32,
    /// 后台自动更新 GeoIP / GeoSite 数据库
    #[serde(default = "default_true")]
    pub geodata_auto_update: bool,
    /// Geo 数据更新间隔（小时，0 = 关闭）
    #[serde(default = "default_daily_interval")]
    pub geodata_update_interval_hours: u32,
    /// 后台自动检查并更新 Mihomo 内核
    #[serde(default = "default_true")]
    pub core_auto_update: bool,
    /// 内核更新检查间隔（小时，0 = 关闭）
    #[serde(default = "default_daily_interval")]
    pub core_update_interval_hours: u32,
    /// 后台自动检查桌面应用更新
    #[serde(default = "default_true")]
    pub app_auto_check: bool,
    /// 应用更新检查间隔（小时，0 = 关闭）
    #[serde(default = "default_daily_interval")]
    pub app_auto_check_interval_hours: u32,
    /// 日志按天保留的天数
    #[serde(default = "default_log_retention_days")]
    pub log_retention_days: u32,
    /// Mihomo 内核日志级别：`error` / `warning`（默认）/ `info` / `debug`。
    /// 默认 `warning` 避免每条连接写一行日志。
    #[serde(default = "default_core_log_level")]
    pub core_log_level: String,
    /// 定时/自动测速后自动切换到延迟最低的节点（仅 Selector 组）。
    #[serde(default)]
    pub auto_select_fastest: bool,
    /// TUN DNS 策略：`leak_safe`（默认防泄露）、`custom`、`profile`。
    #[serde(default = "default_tun_dns_policy")]
    pub tun_dns_policy: String,
    /// `custom` 策略下的加密 DNS 上游（逗号/换行分隔）。
    #[serde(default = "default_tun_dns_nameservers")]
    pub tun_dns_nameservers: String,
}

fn default_true() -> bool {
    true
}

fn default_auto_test_interval() -> u32 {
    60
}

/// Default Mihomo log level: quiet enough to skip per-connection log lines.
pub const DEFAULT_CORE_LOG_LEVEL: &str = "warning";

fn default_core_log_level() -> String {
    DEFAULT_CORE_LOG_LEVEL.to_string()
}

/// Supported Mihomo `log-level` values (`silent` is intentionally omitted: an
/// absent log stream looks like a failure in the Logs page).
pub fn is_supported_core_log_level(level: &str) -> bool {
    matches!(level, "error" | "warning" | "info" | "debug")
}

/// Default Mihomo `find-process-mode`: only look up processes when needed.
pub const DEFAULT_FIND_PROCESS_MODE: &str = "strict";

fn default_find_process_mode() -> String {
    DEFAULT_FIND_PROCESS_MODE.to_string()
}

/// Supported Mihomo `find-process-mode` values.
pub fn is_supported_find_process_mode(mode: &str) -> bool {
    matches!(mode, "off" | "strict" | "always")
}

fn default_subscription_update_interval() -> u32 {
    12
}

fn default_daily_interval() -> u32 {
    24
}

fn default_log_retention_days() -> u32 {
    crate::core::logging::DEFAULT_LOG_RETENTION_DAYS
}

fn default_tun_dns_policy() -> String {
    "leak_safe".to_string()
}

fn default_tun_dns_nameservers() -> String {
    "https://1.1.1.1/dns-query, https://8.8.8.8/dns-query".to_string()
}

/// Frontend-facing settings snapshot: identical to [`AppSettings`] minus the
/// controller bearer secret, which never leaves the Rust side.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsView {
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub ipv6: bool,
    pub mode: String,
    pub system_proxy: bool,
    pub tun_enabled: bool,
    pub leak_protection_enabled: bool,
    pub leak_protection_strict: bool,
    pub controller_port: u16,
    pub bypass_list: String,
    pub autostart: bool,
    pub silent_start: bool,
    pub tray_speed: bool,
    pub find_process_mode: String,
    pub active_profile_id: Option<String>,
    pub composition: ProfileComposition,
    pub auto_test_on_startup: bool,
    pub auto_test_on_enter: bool,
    pub auto_test_interval_min: u32,
    pub auto_update_subscriptions: bool,
    pub subscription_update_interval_hours: u32,
    pub geodata_auto_update: bool,
    pub geodata_update_interval_hours: u32,
    pub core_auto_update: bool,
    pub core_update_interval_hours: u32,
    pub app_auto_check: bool,
    pub app_auto_check_interval_hours: u32,
    pub log_retention_days: u32,
    pub core_log_level: String,
    pub auto_select_fastest: bool,
    pub tun_dns_policy: String,
    pub tun_dns_nameservers: String,
}

impl From<&AppSettings> for AppSettingsView {
    fn from(settings: &AppSettings) -> Self {
        Self {
            mixed_port: settings.mixed_port,
            allow_lan: settings.allow_lan,
            ipv6: settings.ipv6,
            mode: settings.mode.clone(),
            system_proxy: settings.system_proxy,
            tun_enabled: settings.tun_enabled,
            leak_protection_enabled: settings.leak_protection_enabled,
            leak_protection_strict: settings.leak_protection_strict,
            controller_port: settings.controller_port,
            bypass_list: settings.bypass_list.clone(),
            autostart: settings.autostart,
            silent_start: settings.silent_start,
            tray_speed: settings.tray_speed,
            find_process_mode: settings.find_process_mode.clone(),
            active_profile_id: settings.active_profile_id.clone(),
            composition: settings.composition.clone(),
            auto_test_on_startup: settings.auto_test_on_startup,
            auto_test_on_enter: settings.auto_test_on_enter,
            auto_test_interval_min: settings.auto_test_interval_min,
            auto_update_subscriptions: settings.auto_update_subscriptions,
            subscription_update_interval_hours: settings.subscription_update_interval_hours,
            geodata_auto_update: settings.geodata_auto_update,
            geodata_update_interval_hours: settings.geodata_update_interval_hours,
            core_auto_update: settings.core_auto_update,
            core_update_interval_hours: settings.core_update_interval_hours,
            app_auto_check: settings.app_auto_check,
            app_auto_check_interval_hours: settings.app_auto_check_interval_hours,
            log_retention_days: settings.log_retention_days,
            core_log_level: settings.core_log_level.clone(),
            auto_select_fastest: settings.auto_select_fastest,
            tun_dns_policy: settings.tun_dns_policy.clone(),
            tun_dns_nameservers: settings.tun_dns_nameservers.clone(),
        }
    }
}

/// Split a comma/newline separated DNS upstream list.
pub fn parse_dns_nameservers(raw: &str) -> Vec<String> {
    raw.split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect()
}

/// Any encrypted DNS transport accepted in the synthesized runtime config.
pub fn is_encrypted_dns_server(entry: &str) -> bool {
    let lower = entry.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("tls://")
        || lower.starts_with("quic://")
        || lower.starts_with("h3://")
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mixed_port: 7897,
            allow_lan: false,
            ipv6: false,
            mode: "rule".to_string(),
            system_proxy: false,
            tun_enabled: false,
            leak_protection_enabled: false,
            leak_protection_strict: false,
            controller_port: 9097,
            controller_secret: Uuid::new_v4().simple().to_string(),
            bypass_list: "127.0.0.1, localhost, *.local, 192.168.0.0/16, 10.0.0.0/8".to_string(),
            autostart: false,
            silent_start: false,
            tray_speed: true,
            find_process_mode: default_find_process_mode(),
            active_profile_id: None,
            composition: ProfileComposition::default(),
            auto_test_on_startup: true,
            auto_test_on_enter: true,
            auto_test_interval_min: default_auto_test_interval(),
            auto_update_subscriptions: true,
            subscription_update_interval_hours: default_subscription_update_interval(),
            geodata_auto_update: true,
            geodata_update_interval_hours: default_daily_interval(),
            core_auto_update: true,
            core_update_interval_hours: default_daily_interval(),
            app_auto_check: true,
            app_auto_check_interval_hours: default_daily_interval(),
            log_retention_days: default_log_retention_days(),
            core_log_level: default_core_log_level(),
            auto_select_fastest: false,
            tun_dns_policy: default_tun_dns_policy(),
            tun_dns_nameservers: default_tun_dns_nameservers(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    pub mixed_port: Option<u16>,
    pub allow_lan: Option<bool>,
    pub ipv6: Option<bool>,
    pub mode: Option<String>,
    pub system_proxy: Option<bool>,
    pub tun_enabled: Option<bool>,
    pub controller_port: Option<u16>,
    pub bypass_list: Option<String>,
    pub autostart: Option<bool>,
    pub silent_start: Option<bool>,
    pub tray_speed: Option<bool>,
    pub find_process_mode: Option<String>,
    pub auto_test_on_startup: Option<bool>,
    pub auto_test_on_enter: Option<bool>,
    pub auto_test_interval_min: Option<u32>,
    pub auto_update_subscriptions: Option<bool>,
    pub subscription_update_interval_hours: Option<u32>,
    pub geodata_auto_update: Option<bool>,
    pub geodata_update_interval_hours: Option<u32>,
    pub core_auto_update: Option<bool>,
    pub core_update_interval_hours: Option<u32>,
    pub app_auto_check: Option<bool>,
    pub app_auto_check_interval_hours: Option<u32>,
    pub log_retention_days: Option<u32>,
    pub core_log_level: Option<String>,
    pub auto_select_fastest: Option<bool>,
    pub tun_dns_policy: Option<String>,
    pub tun_dns_nameservers: Option<String>,
}

impl SettingsPatch {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(port) = self.mixed_port {
            if port < 1024 {
                return Err(t!("core.models.app.invalidProxyPort", port = port));
            }
        }
        if let Some(port) = self.controller_port {
            if port < 1024 {
                return Err(t!("core.models.app.invalidControllerPort", port = port));
            }
        }
        if let Some(ref mode) = self.mode {
            if !matches!(mode.as_str(), "rule" | "global" | "direct") {
                return Err(t!("commands.unsupportedProxyMode", mode = mode));
            }
        }
        if let Some(value) = self.log_retention_days {
            if !(1..=365).contains(&value) {
                return Err(t!("core.models.app.logRetentionRange"));
            }
        }
        if let Some(ref level) = self.core_log_level {
            if !is_supported_core_log_level(level) {
                return Err(t!("core.models.app.unsupportedLogLevel", level = level));
            }
        }
        if let Some(ref mode) = self.find_process_mode {
            if !is_supported_find_process_mode(mode) {
                return Err(t!("core.models.app.unsupportedProcessMode", mode = mode));
            }
        }
        if let Some(ref policy) = self.tun_dns_policy {
            if !matches!(policy.as_str(), "leak_safe" | "custom" | "profile") {
                return Err(t!("core.models.app.unsupportedDnsPolicy", policy = policy));
            }
        }
        if let Some(ref raw) = self.tun_dns_nameservers {
            let servers = parse_dns_nameservers(raw);
            if servers.is_empty() {
                return Err(t!("core.models.app.dnsUpstreamEmpty"));
            }
            if servers.len() > 8 {
                return Err(t!("core.models.app.dnsUpstreamMax"));
            }
            for server in &servers {
                if !is_encrypted_dns_server(server) {
                    return Err(t!(
                        "core.models.app.dnsUpstreamMustBeEncrypted",
                        server = server
                    ));
                }
            }
        }
        Ok(())
    }
}

impl AppSettings {
    /// Clamp enum-like fields loaded from disk so a hand-edited or restored
    /// `settings.json` cannot break runtime synthesis or the settings UI.
    pub fn sanitized(mut self) -> Self {
        if !is_supported_core_log_level(&self.core_log_level) {
            self.core_log_level = default_core_log_level();
        }
        if !is_supported_find_process_mode(&self.find_process_mode) {
            self.find_process_mode = default_find_process_mode();
        }
        if self.controller_secret.trim().is_empty() {
            self.controller_secret = Uuid::new_v4().simple().to_string();
        }
        self.composition = self.composition.deduped();
        // Auto-migrate legacy single-profile settings.json into composition.
        if self.composition.is_empty() {
            if let Some(active_id) = self
                .active_profile_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                self.composition.sources.push(CompositionSource {
                    profile_id: active_id.to_string(),
                    mode: CompositionSourceMode::Full,
                });
            }
        }
        self.active_profile_id = self.composition.primary_profile_id().map(ToOwned::to_owned);
        self
    }

    pub fn set_composition(&mut self, composition: ProfileComposition) {
        self.composition = composition.deduped();
        self.active_profile_id = self.composition.primary_profile_id().map(ToOwned::to_owned);
    }

    pub fn apply_patch(&mut self, patch: &SettingsPatch) {
        if let Some(v) = patch.mixed_port {
            self.mixed_port = v;
        }
        if let Some(v) = patch.allow_lan {
            self.allow_lan = v;
        }
        if let Some(v) = patch.ipv6 {
            self.ipv6 = v;
        }
        if let Some(ref v) = patch.mode {
            self.mode = v.clone();
        }
        if let Some(v) = patch.system_proxy {
            self.system_proxy = v;
        }
        if let Some(v) = patch.tun_enabled {
            self.tun_enabled = v;
        }
        if let Some(v) = patch.controller_port {
            self.controller_port = v;
        }
        if let Some(ref v) = patch.bypass_list {
            self.bypass_list = v.clone();
        }
        if let Some(v) = patch.autostart {
            self.autostart = v;
        }
        if let Some(v) = patch.silent_start {
            self.silent_start = v;
        }
        if let Some(v) = patch.tray_speed {
            self.tray_speed = v;
        }
        if let Some(ref v) = patch.find_process_mode {
            self.find_process_mode = v.clone();
        }
        if let Some(v) = patch.auto_test_on_startup {
            self.auto_test_on_startup = v;
        }
        if let Some(v) = patch.auto_test_on_enter {
            self.auto_test_on_enter = v;
        }
        if let Some(v) = patch.auto_test_interval_min {
            self.auto_test_interval_min = v;
        }
        if let Some(v) = patch.auto_update_subscriptions {
            self.auto_update_subscriptions = v;
        }
        if let Some(v) = patch.subscription_update_interval_hours {
            self.subscription_update_interval_hours = v;
        }
        if let Some(v) = patch.geodata_auto_update {
            self.geodata_auto_update = v;
        }
        if let Some(v) = patch.geodata_update_interval_hours {
            self.geodata_update_interval_hours = v;
        }
        if let Some(v) = patch.core_auto_update {
            self.core_auto_update = v;
        }
        if let Some(v) = patch.core_update_interval_hours {
            self.core_update_interval_hours = v;
        }
        if let Some(v) = patch.app_auto_check {
            self.app_auto_check = v;
        }
        if let Some(v) = patch.app_auto_check_interval_hours {
            self.app_auto_check_interval_hours = v;
        }
        if let Some(v) = patch.log_retention_days {
            self.log_retention_days = v;
        }
        if let Some(ref v) = patch.core_log_level {
            self.core_log_level = v.clone();
        }
        if let Some(v) = patch.auto_select_fastest {
            self.auto_select_fastest = v;
        }
        if let Some(v) = &patch.tun_dns_policy {
            self.tun_dns_policy = v.clone();
        }
        if let Some(v) = &patch.tun_dns_nameservers {
            self.tun_dns_nameservers = v.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_active_profile_id_migrates_into_composition() {
        let settings = AppSettings {
            active_profile_id: Some("legacy-1".to_string()),
            composition: ProfileComposition::default(),
            ..AppSettings::default()
        };

        let sanitized = settings.sanitized();
        assert_eq!(sanitized.composition.sources.len(), 1);
        assert_eq!(sanitized.composition.sources[0].profile_id, "legacy-1");
        assert_eq!(
            sanitized.composition.sources[0].mode,
            CompositionSourceMode::Full
        );
        assert_eq!(sanitized.active_profile_id.as_deref(), Some("legacy-1"));
    }

    #[test]
    fn composition_dedups_and_syncs_primary_active_profile_id() {
        let mut settings = AppSettings::default();
        settings.set_composition(ProfileComposition {
            sources: vec![
                CompositionSource {
                    profile_id: "p1".into(),
                    mode: CompositionSourceMode::Full,
                },
                CompositionSource {
                    profile_id: "p1".into(),
                    mode: CompositionSourceMode::NodesOnly,
                },
                CompositionSource {
                    profile_id: "p2".into(),
                    mode: CompositionSourceMode::NodesOnly,
                },
            ],
        });
        assert_eq!(settings.composition.sources.len(), 2);
        assert_eq!(settings.active_profile_id.as_deref(), Some("p1"));
    }
}
