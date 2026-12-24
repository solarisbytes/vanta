use crate::core::cli_proxy::{self, ShellProfile};
use crate::core::manager::CoreManager;
use crate::core::models::{NetworkSensorStatus, SystemProxyObservedView, TunSensorStatus};
use crate::core::runtime_dns::RuntimeDnsConfig;
use crate::platform::service;
use crate::platform::system_proxy::SystemProxyManager;
use crate::t;
use chrono::Utc;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

pub fn home_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    let key = "USERPROFILE";
    #[cfg(not(target_os = "windows"))]
    let key = "HOME";
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| t!("core.proxy_sensor.homeDirMissing"))
}

fn is_tun_interface_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.starts_with("utun")
        || lower.starts_with("tun")
        || lower.starts_with("wintun")
        || lower.contains("mihomo")
}

fn find_tun_interface() -> (Option<String>, Option<String>) {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return (None, None);
    };
    let mut fallback: Option<(String, String)> = None;
    for iface in interfaces {
        if !is_tun_interface_name(&iface.name) {
            continue;
        }
        let ip = iface.addr.ip();
        if ip.is_loopback() {
            continue;
        }
        if matches!(ip, IpAddr::V4(_)) {
            return (Some(iface.name), Some(ip.to_string()));
        }
        if fallback.is_none() {
            fallback = Some((iface.name, ip.to_string()));
        }
    }
    match fallback {
        Some((name, address)) => (Some(name), Some(address)),
        None => (None, None),
    }
}

async fn probe_system_proxy(mixed_port: u16) -> SystemProxyObservedView {
    let observed = tokio::task::spawn_blocking(SystemProxyManager::probe_os)
        .await
        .ok()
        .flatten();
    match observed {
        Some(observed) => {
            let matches_vanta = observed.matches_vanta(mixed_port);
            SystemProxyObservedView {
                available: true,
                enabled: observed.enabled,
                host: observed.host,
                port: observed.port,
                matches_vanta,
            }
        }
        None => SystemProxyObservedView {
            available: false,
            enabled: false,
            host: String::new(),
            port: 0,
            matches_vanta: false,
        },
    }
}

pub async fn status(core: &CoreManager) -> Result<NetworkSensorStatus, String> {
    let settings = core.settings.lock().await.clone();
    let mixed_port = settings.mixed_port;
    let core_running = core.status().await.core_running;
    let runtime = RuntimeDnsConfig::load(&core.paths.runtime_yaml);
    let runtime_enabled = runtime.runtime_available && runtime.tun_enable;
    let root = core.paths.root.clone();
    let home = home_dir()?;
    let shell = ShellProfile::detect(&home);

    let system_proxy = probe_system_proxy(mixed_port).await;
    let (interface_name, interface_address) = tokio::task::spawn_blocking(find_tun_interface)
        .await
        .unwrap_or((None, None));
    let tun = TunSensorStatus {
        configured: settings.tun_enabled,
        core_running,
        runtime_enabled,
        interface_found: interface_name.is_some(),
        interface_name,
        interface_address,
        supported: service::is_supported(),
    };

    let (terminal, tools, ownership_error) = tokio::task::spawn_blocking(move || {
        let terminal = cli_proxy::terminal_env_status(&shell);
        let (tools, ownership_error) = cli_proxy::cli_statuses(&root, &home, &shell, mixed_port);
        (terminal, tools, ownership_error)
    })
    .await
    .map_err(|err| t!("core.proxy_sensor.taskFailed", e = err))?;

    Ok(NetworkSensorStatus {
        mixed_port,
        system_proxy,
        tun,
        terminal,
        tools,
        ownership_error,
        captured_at: Utc::now().timestamp_millis(),
    })
}

pub fn apply(
    root: &Path,
    home: &Path,
    shell: &ShellProfile,
    tool: &str,
    host: &str,
    mixed_port: u16,
) -> Result<(), String> {
    cli_proxy::apply_cli_proxy(root, home, shell, tool, host, mixed_port)
}

pub fn clear(root: &Path, home: &Path, tool: &str) -> Result<(), String> {
    cli_proxy::clear_cli_proxy(root, home, tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tun_interface_names_only() {
        assert!(is_tun_interface_name("utun4"));
        assert!(is_tun_interface_name("tun0"));
        assert!(is_tun_interface_name("wintun"));
        assert!(is_tun_interface_name("Mihomo"));
        assert!(!is_tun_interface_name("en0"));
        assert!(!is_tun_interface_name("tailscale0"));
    }
}
