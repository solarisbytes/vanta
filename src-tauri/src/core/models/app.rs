use crate::core::models::{CompositionSource, CompositionSourceMode, ProfileComposition};
use crate::t;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri_plugin_global_shortcut::Shortcut;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanAddress {
    pub interface: String,
    pub ip: String,
}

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
    #[serde(default)]
    pub tray_speed: bool,
    /// 进程识别模式（Mihomo `find-process-mode`）：`off` / `strict`（默认）/ `always`
    #[serde(default = "default_find_process_mode")]
    pub find_process_mode: String,
    pub active_profile_id: Option<String>,
    /// Multi-profile composition recipe; index 0 is highest priority.
    #[serde(default)]
    pub composition: ProfileComposition,
    /// 过滤订阅中的信息节点（剩余流量、到期时间等无服务器信息的条目）
    #[serde(default = "default_true")]
    pub filter_info_nodes: bool,
    /// 额外的节点名屏蔽词（不区分大小写的子串匹配）
    #[serde(default)]
    pub info_node_blocklist: Vec<String>,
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
    #[serde(default = "default_true", alias = "autoUpdateSubscriptions")]
    pub auto_update_profiles: bool,
    /// 订阅更新间隔（小时，0 = 关闭）
    #[serde(
        default = "default_profile_update_interval",
        alias = "subscriptionUpdateIntervalHours"
    )]
    pub profile_update_interval_hours: u32,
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
    /// 后台自动更新远程规则包
    #[serde(default = "default_true")]
    pub remote_rules_auto_update: bool,
    /// 远程规则包更新间隔（小时，0 = 关闭）
    #[serde(default = "default_daily_interval")]
    pub remote_rules_update_interval_hours: u32,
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
    /// 节点连续失败时自动故障切换（仅 Selector 组，后端健康采样驱动）。
    #[serde(default)]
    pub auto_failover_enabled: bool,
    /// TUN DNS 策略：`leak_safe`（默认防泄露）、`custom`、`profile`。
    #[serde(default = "default_tun_dns_policy")]
    pub tun_dns_policy: String,
    /// `custom` 策略下的加密 DNS 上游（逗号/换行分隔）。
    #[serde(default = "default_tun_dns_nameservers")]
    pub tun_dns_nameservers: String,
    /// TUN 网络栈：`mixed`（默认）/ `system` / `gvisor`。
    #[serde(default = "default_tun_stack")]
    pub tun_stack: String,
    /// TUN 严格路由开关（默认开启）。
    #[serde(default = "default_true")]
    pub tun_strict_route: bool,
    /// 绕过代理直连的单一列表，派生到 `route-exclude-address` / `fake-ip-filter` / `Guard` 规则。
    #[serde(default)]
    pub bypass_entries: Vec<BypassEntry>,
    /// 全局测速 URL（单一来源，供 controller、托盘与健康检查共用）。
    #[serde(default = "default_delay_test_url")]
    pub delay_test_url: String,
    /// 托盘菜单固定展示的 Selector 策略组（上限 3 个）。
    #[serde(default)]
    pub pinned_tray_groups: Vec<String>,
    /// 全局快捷键配置（默认全部未绑定）。
    #[serde(default)]
    pub global_shortcuts: GlobalShortcutSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutSettings {
    #[serde(default)]
    pub toggle_system_proxy: Option<String>,
    #[serde(default)]
    pub toggle_tun: Option<String>,
    #[serde(default)]
    pub cycle_mode: Option<String>,
    #[serde(default)]
    pub toggle_window: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutActionStatus {
    pub action: String,
    pub shortcut: Option<String>,
    pub registered: bool,
    pub error: Option<String>,
}

const MAX_SHORTCUT_LEN: usize = 64;

fn parse_shortcut_opt(raw: Option<&str>) -> Result<Option<(String, Shortcut)>, String> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > MAX_SHORTCUT_LEN || text.chars().any(char::is_control) {
        return Err(t!("core.models.app.invalidGlobalShortcut", value = text));
    }
    let parsed = text
        .parse::<Shortcut>()
        .map_err(|_| t!("core.models.app.invalidGlobalShortcut", value = text))?;
    Ok(Some((text.to_string(), parsed)))
}

pub fn normalize_and_validate_global_shortcuts(
    settings: &GlobalShortcutSettings,
) -> Result<GlobalShortcutSettings, String> {
    let mut seen = HashSet::new();
    let mut normalize = |raw: Option<&str>| -> Result<Option<String>, String> {
        let Some((text, parsed)) = parse_shortcut_opt(raw)? else {
            return Ok(None);
        };
        if !seen.insert(parsed) {
            return Err(t!("core.models.app.duplicateGlobalShortcut", value = text));
        }
        Ok(Some(text))
    };
    Ok(GlobalShortcutSettings {
        toggle_system_proxy: normalize(settings.toggle_system_proxy.as_deref())?,
        toggle_tun: normalize(settings.toggle_tun.as_deref())?,
        cycle_mode: normalize(settings.cycle_mode.as_deref())?,
        toggle_window: normalize(settings.toggle_window.as_deref())?,
    })
}

fn sanitize_global_shortcuts(settings: GlobalShortcutSettings) -> GlobalShortcutSettings {
    let mut seen = HashSet::new();
    let mut keep_valid = |raw: Option<&str>| -> Option<String> {
        let Ok(Some((text, parsed))) = parse_shortcut_opt(raw) else {
            return None;
        };
        seen.insert(parsed).then_some(text)
    };
    GlobalShortcutSettings {
        toggle_system_proxy: keep_valid(settings.toggle_system_proxy.as_deref()),
        toggle_tun: keep_valid(settings.toggle_tun.as_deref()),
        cycle_mode: keep_valid(settings.cycle_mode.as_deref()),
        toggle_window: keep_valid(settings.toggle_window.as_deref()),
    }
}

/// Typed bypass entry derived to `tun.route-exclude-address`, `dns.fake-ip-filter`,
/// and `RuleSource::Guard` DIRECT rules.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum BypassEntry {
    Cidr(String),
    DomainSuffix(String),
}

pub const DEFAULT_TUN_STACK: &str = "mixed";
pub const DEFAULT_DELAY_TEST_URL: &str = "https://www.gstatic.com/generate_204";
pub const MAX_BYPASS_ENTRIES: usize = 64;
pub const MAX_PINNED_TRAY_GROUPS: usize = 3;
pub const MAX_INFO_NODE_BLOCKLIST: usize = 64;
pub const MAX_INFO_NODE_KEYWORD_CHARS: usize = 64;

fn default_tun_stack() -> String {
    DEFAULT_TUN_STACK.to_string()
}

fn default_delay_test_url() -> String {
    DEFAULT_DELAY_TEST_URL.to_string()
}

pub fn is_supported_tun_stack(stack: &str) -> bool {
    matches!(stack, "mixed" | "system" | "gvisor")
}

pub fn is_valid_delay_test_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return false;
    }
    url::Url::parse(trimmed)
        .ok()
        .is_some_and(|parsed| parsed.scheme() == "https" && parsed.host_str().is_some())
}

/// Single resolved delay-test URL shared by controller probes, composed `AUTO`
/// groups, and policy-generated probe groups.
pub fn effective_delay_test_url(settings: &AppSettings) -> &str {
    let trimmed = settings.delay_test_url.trim();
    if is_valid_delay_test_url(trimmed) {
        trimmed
    } else {
        DEFAULT_DELAY_TEST_URL
    }
}

/// Effective OS system-proxy bypass list derived from `bypass_list` plus any
/// validated `bypass_entries`, keeping order and deduplicating case-insensitively.
pub fn effective_system_proxy_bypass(settings: &AppSettings) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut push_unique = |entry: &str| {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            return;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            out.push(trimmed.to_string());
        }
    };

    for item in settings.bypass_list.split([',', '\n', '\r', ';']) {
        push_unique(item);
    }
    for entry in &settings.bypass_entries {
        let Ok(normalized) = normalize_and_validate_bypass_entry(entry) else {
            continue;
        };
        match normalized {
            BypassEntry::Cidr(cidr) => push_unique(&cidr),
            BypassEntry::DomainSuffix(suffix) => push_unique(&format!("*.{suffix}")),
        }
    }
    out.join(", ")
}

pub fn normalize_and_validate_bypass_entry(entry: &BypassEntry) -> Result<BypassEntry, String> {
    match entry {
        BypassEntry::Cidr(raw) => {
            let trimmed = raw.trim();
            let (addr_str, prefix_str) = trimmed
                .split_once('/')
                .ok_or_else(|| t!("core.models.app.invalidBypassCidr", value = trimmed))?;
            let addr: std::net::IpAddr = addr_str
                .trim()
                .parse()
                .map_err(|_| t!("core.models.app.invalidBypassCidr", value = trimmed))?;
            let prefix: u8 = prefix_str
                .trim()
                .parse()
                .map_err(|_| t!("core.models.app.invalidBypassCidr", value = trimmed))?;
            let canonical_addr = match addr {
                std::net::IpAddr::V4(v4) if (1..=32).contains(&prefix) => {
                    let mask = u32::MAX << (32 - prefix);
                    std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from(v4) & mask))
                }
                std::net::IpAddr::V6(v6) if (1..=128).contains(&prefix) => {
                    let mask = u128::MAX << (128 - prefix);
                    std::net::IpAddr::V6(std::net::Ipv6Addr::from(u128::from(v6) & mask))
                }
                // Reject `/0` or out-of-range prefixes so a single typo cannot bypass all traffic.
                _ => return Err(t!("core.models.app.invalidBypassCidr", value = trimmed)),
            };
            Ok(BypassEntry::Cidr(format!("{canonical_addr}/{prefix}")))
        }
        BypassEntry::DomainSuffix(raw) => {
            let mut normalized = raw.trim().to_ascii_lowercase();
            while let Some(rest) = normalized
                .strip_prefix("+.")
                .or_else(|| normalized.strip_prefix("*."))
                .or_else(|| normalized.strip_prefix('.'))
            {
                normalized = rest.to_string();
            }
            if normalized.is_empty()
                || normalized.len() > 253
                || normalized.ends_with('.')
                || normalized.parse::<std::net::IpAddr>().is_ok()
                || normalized
                    .chars()
                    .any(|c| c.is_whitespace() || c == ',' || c.is_control())
            {
                return Err(t!(
                    "core.models.app.invalidBypassDomain",
                    value = raw.trim()
                ));
            }
            for label in normalized.split('.') {
                if label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    return Err(t!(
                        "core.models.app.invalidBypassDomain",
                        value = raw.trim()
                    ));
                }
            }
            Ok(BypassEntry::DomainSuffix(normalized))
        }
    }
}

fn sanitize_bypass_entries(entries: Vec<BypassEntry>) -> Vec<BypassEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in entries {
        let Ok(normalized) = normalize_and_validate_bypass_entry(&entry) else {
            continue;
        };
        let key = match &normalized {
            BypassEntry::Cidr(v) => format!("cidr:{}", v.to_ascii_lowercase()),
            BypassEntry::DomainSuffix(v) => format!("domain:{}", v.to_ascii_lowercase()),
        };
        if seen.insert(key) {
            out.push(normalized);
            if out.len() >= MAX_BYPASS_ENTRIES {
                break;
            }
        }
    }
    out
}

pub fn normalize_info_node_keyword(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_INFO_NODE_KEYWORD_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return Err(t!(
            "core.models.app.invalidInfoNodeKeyword",
            value = trimmed
        ));
    }
    Ok(trimmed.to_string())
}

fn sanitize_info_node_blocklist(entries: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in entries {
        let Ok(keyword) = normalize_info_node_keyword(&raw) else {
            continue;
        };
        if seen.insert(keyword.to_lowercase()) {
            out.push(keyword);
            if out.len() >= MAX_INFO_NODE_BLOCKLIST {
                break;
            }
        }
    }
    out
}

fn sanitize_pinned_tray_groups(groups: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for name in groups {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
            if out.len() >= MAX_PINNED_TRAY_GROUPS {
                break;
            }
        }
    }
    out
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

fn default_profile_update_interval() -> u32 {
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
    pub filter_info_nodes: bool,
    pub info_node_blocklist: Vec<String>,
    pub auto_test_on_startup: bool,
    pub auto_test_on_enter: bool,
    pub auto_test_interval_min: u32,
    pub auto_update_profiles: bool,
    pub profile_update_interval_hours: u32,
    pub geodata_auto_update: bool,
    pub geodata_update_interval_hours: u32,
    pub core_auto_update: bool,
    pub core_update_interval_hours: u32,
    pub remote_rules_auto_update: bool,
    pub remote_rules_update_interval_hours: u32,
    pub app_auto_check: bool,
    pub app_auto_check_interval_hours: u32,
    pub log_retention_days: u32,
    pub core_log_level: String,
    pub auto_select_fastest: bool,
    pub auto_failover_enabled: bool,
    pub tun_dns_policy: String,
    pub tun_dns_nameservers: String,
    pub tun_stack: String,
    pub tun_strict_route: bool,
    pub bypass_entries: Vec<BypassEntry>,
    pub delay_test_url: String,
    pub pinned_tray_groups: Vec<String>,
    pub global_shortcuts: GlobalShortcutSettings,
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
            filter_info_nodes: settings.filter_info_nodes,
            info_node_blocklist: settings.info_node_blocklist.clone(),
            auto_test_on_startup: settings.auto_test_on_startup,
            auto_test_on_enter: settings.auto_test_on_enter,
            auto_test_interval_min: settings.auto_test_interval_min,
            auto_update_profiles: settings.auto_update_profiles,
            profile_update_interval_hours: settings.profile_update_interval_hours,
            geodata_auto_update: settings.geodata_auto_update,
            geodata_update_interval_hours: settings.geodata_update_interval_hours,
            core_auto_update: settings.core_auto_update,
            core_update_interval_hours: settings.core_update_interval_hours,
            remote_rules_auto_update: settings.remote_rules_auto_update,
            remote_rules_update_interval_hours: settings.remote_rules_update_interval_hours,
            app_auto_check: settings.app_auto_check,
            app_auto_check_interval_hours: settings.app_auto_check_interval_hours,
            log_retention_days: settings.log_retention_days,
            core_log_level: settings.core_log_level.clone(),
            auto_select_fastest: settings.auto_select_fastest,
            auto_failover_enabled: settings.auto_failover_enabled,
            tun_dns_policy: settings.tun_dns_policy.clone(),
            tun_dns_nameservers: settings.tun_dns_nameservers.clone(),
            tun_stack: settings.tun_stack.clone(),
            tun_strict_route: settings.tun_strict_route,
            bypass_entries: settings.bypass_entries.clone(),
            delay_test_url: settings.delay_test_url.clone(),
            pinned_tray_groups: settings.pinned_tray_groups.clone(),
            global_shortcuts: settings.global_shortcuts.clone(),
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
            tray_speed: false,
            find_process_mode: default_find_process_mode(),
            active_profile_id: None,
            composition: ProfileComposition::default(),
            filter_info_nodes: true,
            info_node_blocklist: Vec::new(),
            auto_test_on_startup: true,
            auto_test_on_enter: true,
            auto_test_interval_min: default_auto_test_interval(),
            auto_update_profiles: true,
            profile_update_interval_hours: default_profile_update_interval(),
            geodata_auto_update: true,
            geodata_update_interval_hours: default_daily_interval(),
            core_auto_update: true,
            core_update_interval_hours: default_daily_interval(),
            remote_rules_auto_update: true,
            remote_rules_update_interval_hours: default_daily_interval(),
            app_auto_check: true,
            app_auto_check_interval_hours: default_daily_interval(),
            log_retention_days: default_log_retention_days(),
            core_log_level: default_core_log_level(),
            auto_select_fastest: false,
            auto_failover_enabled: false,
            tun_dns_policy: default_tun_dns_policy(),
            tun_dns_nameservers: default_tun_dns_nameservers(),
            tun_stack: default_tun_stack(),
            tun_strict_route: true,
            bypass_entries: Vec::new(),
            delay_test_url: default_delay_test_url(),
            pinned_tray_groups: Vec::new(),
            global_shortcuts: GlobalShortcutSettings::default(),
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
    pub filter_info_nodes: Option<bool>,
    pub info_node_blocklist: Option<Vec<String>>,
    pub auto_test_on_startup: Option<bool>,
    pub auto_test_on_enter: Option<bool>,
    pub auto_test_interval_min: Option<u32>,
    pub auto_update_profiles: Option<bool>,
    pub profile_update_interval_hours: Option<u32>,
    pub geodata_auto_update: Option<bool>,
    pub geodata_update_interval_hours: Option<u32>,
    pub core_auto_update: Option<bool>,
    pub core_update_interval_hours: Option<u32>,
    pub remote_rules_auto_update: Option<bool>,
    pub remote_rules_update_interval_hours: Option<u32>,
    pub app_auto_check: Option<bool>,
    pub app_auto_check_interval_hours: Option<u32>,
    pub log_retention_days: Option<u32>,
    pub core_log_level: Option<String>,
    pub auto_select_fastest: Option<bool>,
    pub auto_failover_enabled: Option<bool>,
    pub tun_dns_policy: Option<String>,
    pub tun_dns_nameservers: Option<String>,
    pub tun_stack: Option<String>,
    pub tun_strict_route: Option<bool>,
    pub bypass_entries: Option<Vec<BypassEntry>>,
    pub delay_test_url: Option<String>,
    pub pinned_tray_groups: Option<Vec<String>>,
    pub global_shortcuts: Option<GlobalShortcutSettings>,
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
        if let Some(value) = self.remote_rules_update_interval_hours {
            if value > crate::core::sources::MAX_INTERVAL_HOURS {
                return Err(t!("core.models.app.remoteRulesIntervalRange"));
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
        if let Some(ref stack) = self.tun_stack {
            if !is_supported_tun_stack(stack) {
                return Err(t!("core.models.app.unsupportedTunStack", stack = stack));
            }
        }
        if let Some(ref entries) = self.bypass_entries {
            if entries.len() > MAX_BYPASS_ENTRIES {
                return Err(t!(
                    "core.models.app.bypassEntriesMax",
                    max = MAX_BYPASS_ENTRIES
                ));
            }
            for entry in entries {
                normalize_and_validate_bypass_entry(entry)?;
            }
        }
        if let Some(ref entries) = self.info_node_blocklist {
            if entries.len() > MAX_INFO_NODE_BLOCKLIST {
                return Err(t!(
                    "core.models.app.infoNodeBlocklistMax",
                    max = MAX_INFO_NODE_BLOCKLIST
                ));
            }
            for entry in entries {
                normalize_info_node_keyword(entry)?;
            }
        }
        if let Some(ref url) = self.delay_test_url {
            if !is_valid_delay_test_url(url) {
                return Err(t!("core.models.app.invalidDelayTestUrl"));
            }
        }
        if let Some(ref groups) = self.pinned_tray_groups {
            if groups.len() > MAX_PINNED_TRAY_GROUPS {
                return Err(t!(
                    "core.models.app.pinnedTrayGroupsMax",
                    max = MAX_PINNED_TRAY_GROUPS
                ));
            }
            if groups.iter().any(|name| name.trim().is_empty()) {
                return Err(t!("core.models.app.invalidPinnedTrayGroup"));
            }
        }
        if let Some(ref shortcuts) = self.global_shortcuts {
            normalize_and_validate_global_shortcuts(shortcuts)?;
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
        if !is_supported_tun_stack(&self.tun_stack) {
            self.tun_stack = default_tun_stack();
        }
        self.bypass_entries = sanitize_bypass_entries(self.bypass_entries);
        self.info_node_blocklist = sanitize_info_node_blocklist(self.info_node_blocklist);
        if !is_valid_delay_test_url(&self.delay_test_url) {
            self.delay_test_url = default_delay_test_url();
        } else {
            self.delay_test_url = self.delay_test_url.trim().to_string();
        }
        self.pinned_tray_groups = sanitize_pinned_tray_groups(self.pinned_tray_groups);
        self.global_shortcuts = sanitize_global_shortcuts(self.global_shortcuts);
        if self.remote_rules_update_interval_hours > crate::core::sources::MAX_INTERVAL_HOURS {
            self.remote_rules_update_interval_hours = default_daily_interval();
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
                    dialer_proxy: None,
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
        if let Some(v) = patch.filter_info_nodes {
            self.filter_info_nodes = v;
        }
        if let Some(ref v) = patch.info_node_blocklist {
            self.info_node_blocklist = sanitize_info_node_blocklist(v.clone());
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
        if let Some(v) = patch.auto_update_profiles {
            self.auto_update_profiles = v;
        }
        if let Some(v) = patch.profile_update_interval_hours {
            self.profile_update_interval_hours = v;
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
        if let Some(v) = patch.remote_rules_auto_update {
            self.remote_rules_auto_update = v;
        }
        if let Some(v) = patch.remote_rules_update_interval_hours {
            self.remote_rules_update_interval_hours = v;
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
        if let Some(v) = patch.auto_failover_enabled {
            self.auto_failover_enabled = v;
        }
        if let Some(v) = &patch.tun_dns_policy {
            self.tun_dns_policy = v.clone();
        }
        if let Some(v) = &patch.tun_dns_nameservers {
            self.tun_dns_nameservers = v.clone();
        }
        if let Some(ref v) = patch.tun_stack {
            self.tun_stack = v.clone();
        }
        if let Some(v) = patch.tun_strict_route {
            self.tun_strict_route = v;
        }
        if let Some(ref v) = patch.bypass_entries {
            self.bypass_entries = sanitize_bypass_entries(v.clone());
        }
        if let Some(ref v) = patch.delay_test_url {
            self.delay_test_url = v.trim().to_string();
        }
        if let Some(ref v) = patch.pinned_tray_groups {
            self.pinned_tray_groups = sanitize_pinned_tray_groups(v.clone());
        }
        if let Some(ref v) = patch.global_shortcuts {
            self.global_shortcuts = sanitize_global_shortcuts(v.clone());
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
                    dialer_proxy: None,
                },
                CompositionSource {
                    profile_id: "p1".into(),
                    mode: CompositionSourceMode::NodesOnly,
                    dialer_proxy: None,
                },
                CompositionSource {
                    profile_id: "p2".into(),
                    mode: CompositionSourceMode::NodesOnly,
                    dialer_proxy: None,
                },
            ],
        });
        assert_eq!(settings.composition.sources.len(), 2);
        assert_eq!(settings.active_profile_id.as_deref(), Some("p1"));
    }

    #[test]
    fn global_shortcut_sanitize_keeps_valid_fields_and_first_duplicate() {
        let settings = AppSettings {
            global_shortcuts: GlobalShortcutSettings {
                toggle_system_proxy: Some("Command+Shift+K".into()),
                toggle_tun: Some("not-a-hotkey".into()),
                cycle_mode: Some("Command+Shift+K".into()),
                toggle_window: Some("F8".into()),
            },
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(
            settings.global_shortcuts.toggle_system_proxy.as_deref(),
            Some("Command+Shift+K")
        );
        assert_eq!(settings.global_shortcuts.toggle_tun, None);
        assert_eq!(settings.global_shortcuts.cycle_mode, None);
        assert_eq!(
            settings.global_shortcuts.toggle_window.as_deref(),
            Some("F8")
        );

        assert!(
            normalize_and_validate_global_shortcuts(&GlobalShortcutSettings {
                toggle_system_proxy: Some("cmd+k".into()),
                toggle_tun: Some("Command+K".into()),
                ..GlobalShortcutSettings::default()
            })
            .is_err()
        );
    }

    #[test]
    fn composition_source_deserializes_without_dialer_proxy() {
        let src: CompositionSource =
            serde_json::from_str(r#"{"profileId":"p1","mode":"nodes-only"}"#).unwrap();
        assert_eq!(src.profile_id, "p1");
        assert_eq!(src.mode, CompositionSourceMode::NodesOnly);
        assert_eq!(src.dialer_proxy, None);
    }

    #[test]
    fn info_node_blocklist_sanitizes_and_validates_keywords() {
        let settings = AppSettings {
            info_node_blocklist: vec![
                "  Traffic  ".into(),
                "traffic".into(),
                "".into(),
                "bad\nkeyword".into(),
            ],
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(settings.info_node_blocklist, vec!["Traffic".to_string()]);
        assert!(settings.filter_info_nodes);

        let patch = SettingsPatch {
            info_node_blocklist: Some(vec!["bad\nkeyword".into()]),
            ..SettingsPatch::default()
        };
        assert!(patch.validate().is_err());
    }
}
