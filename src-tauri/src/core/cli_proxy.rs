use crate::core::models::{CliProxyState, CliProxyStatus, TerminalEnvStatus};
use crate::core::storage::{atomic_write_text, JsonFile, LoadOutcome};
use crate::t;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const TOOL_IDS: [&str; 4] = ["git", "npm", "docker", "homebrew"];
const OWNER_FILE: &str = "cli-proxy-owner.json";
const BLOCK_START: &str = "# >>> vanta homebrew proxy >>>";
const BLOCK_END: &str = "# <<< vanta homebrew proxy <<<";
const GIT_KEYS: [&str; 2] = ["http.proxy", "https.proxy"];
const NPM_KEYS: [&str; 2] = ["proxy", "https-proxy"];
const DOCKER_KEYS: [&str; 2] = ["httpProxy", "httpsProxy"];
const HOMEBREW_KEYS: [&str; 3] = [
    "HOMEBREW_HTTP_PROXY",
    "HOMEBREW_HTTPS_PROXY",
    "HOMEBREW_ALL_PROXY",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellFlavor {
    Posix,
    Fish,
    PowerShell,
}

#[derive(Debug, Clone)]
pub struct ShellProfile {
    pub shell: String,
    pub flavor: ShellFlavor,
    pub rc_path: Option<PathBuf>,
}

impl ShellProfile {
    pub fn detect(home: &Path) -> Self {
        #[cfg(target_os = "windows")]
        let name = "powershell".to_string();
        #[cfg(not(target_os = "windows"))]
        let name = std::env::var("SHELL")
            .ok()
            .and_then(|value| {
                Path::new(&value)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "zsh".to_string()
                } else {
                    "bash".to_string()
                }
            });
        Self::from_shell_name(&name, home)
    }

    pub fn from_shell_name(name: &str, home: &Path) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        let base = lower.rsplit('/').next().unwrap_or(lower.as_str());
        if base.contains("fish") {
            return Self {
                shell: "fish".to_string(),
                flavor: ShellFlavor::Fish,
                rc_path: Some(home.join(".config").join("fish").join("config.fish")),
            };
        }
        if base.contains("powershell") || base == "pwsh" {
            return Self {
                shell: "powershell".to_string(),
                flavor: ShellFlavor::PowerShell,
                rc_path: Some(
                    home.join("Documents")
                        .join("PowerShell")
                        .join("Microsoft.PowerShell_profile.ps1"),
                ),
            };
        }
        if base.contains("zsh") {
            return Self {
                shell: "zsh".to_string(),
                flavor: ShellFlavor::Posix,
                rc_path: Some(home.join(".zshrc")),
            };
        }
        if base.contains("bash") {
            let file = if cfg!(target_os = "macos") {
                ".bash_profile"
            } else {
                ".bashrc"
            };
            return Self {
                shell: "bash".to_string(),
                flavor: ShellFlavor::Posix,
                rc_path: Some(home.join(file)),
            };
        }
        if base == "sh" {
            return Self {
                shell: "sh".to_string(),
                flavor: ShellFlavor::Posix,
                rc_path: Some(home.join(".profile")),
            };
        }
        let (shell, file) = if cfg!(target_os = "macos") {
            ("zsh", ".zshrc")
        } else {
            ("bash", ".bashrc")
        };
        Self {
            shell: shell.to_string(),
            flavor: ShellFlavor::Posix,
            rc_path: Some(home.join(file)),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CliProxyOwnership {
    #[serde(default)]
    entries: BTreeMap<String, ToolOwnership>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolOwnership {
    applied_host: String,
    applied_port: u16,
    applied_url: String,
    previous: ToolPrevious,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ToolPrevious {
    KeyValues {
        values: BTreeMap<String, Vec<String>>,
    },
    Docker {
        default_existed: bool,
        proxies_existed: bool,
        values: BTreeMap<String, Option<String>>,
    },
    Block {
        rc_path: String,
    },
}

fn owner_file_path(root: &Path) -> PathBuf {
    root.join(OWNER_FILE)
}

fn owner_file(root: &Path) -> JsonFile {
    JsonFile::secret(owner_file_path(root))
}

fn remove_file_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(t!("core.cli_proxy.removeFileFailed", e = err)),
    }
}

fn remove_ownership_storage(root: &Path) -> Result<(), String> {
    let path = owner_file_path(root);
    let mut backup = path.clone().into_os_string();
    backup.push(".bak");
    remove_file_if_exists(&path)?;
    remove_file_if_exists(Path::new(&backup))
}

fn save_ownership(root: &Path, ownership: &CliProxyOwnership) -> Result<(), String> {
    if ownership.entries.is_empty() {
        remove_ownership_storage(root)
    } else {
        owner_file(root).save(ownership)
    }
}

fn load_ownership(root: &Path) -> Result<CliProxyOwnership, String> {
    match owner_file(root).load::<CliProxyOwnership>() {
        LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => Ok(value),
        LoadOutcome::Missing => Ok(CliProxyOwnership::default()),
        LoadOutcome::Corrupt { err, .. } => Err(t!("core.cli_proxy.ownershipCorrupt", err = err)),
    }
}

pub fn normalize_proxy_host(raw: &str) -> Result<String, String> {
    if raw.chars().any(|c| c.is_control()) {
        return Err(t!("core.cli_proxy.invalidHost"));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 255 {
        return Err(t!("core.cli_proxy.invalidHost"));
    }
    if trimmed.eq_ignore_ascii_case("localhost") {
        return Ok("localhost".to_string());
    }
    let ip = trimmed
        .parse::<IpAddr>()
        .map_err(|_| t!("core.cli_proxy.invalidHost"))?;
    Ok(ip.to_string())
}

pub fn proxy_url(host: &str, port: u16) -> String {
    if host.parse::<Ipv6Addr>().is_ok() {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    }
}

fn expected_url(entry: Option<&ToolOwnership>, mixed_port: u16) -> String {
    match entry {
        Some(entry) => proxy_url(&entry.applied_host, mixed_port),
        None => proxy_url("127.0.0.1", mixed_port),
    }
}

fn read_text_opt(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(t!(
            "core.storage.readFailed",
            arg0 = path.display().to_string(),
            e = err
        )),
    }
}

fn restore_raw_file(path: &Path, raw: Option<String>) -> Result<(), String> {
    match raw {
        Some(content) => atomic_write_text(path, &content, false),
        None => remove_file_if_exists(path),
    }
}

fn git_get_all(file: &Path, key: &str) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("config")
        .arg("--file")
        .arg(file)
        .arg("--get-all")
        .arg(key)
        .output()
        .map_err(|err| t!("core.cli_proxy.gitUnavailable", e = err))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect());
    }
    if output.status.code() == Some(1) {
        return Ok(Vec::new());
    }
    Err(t!(
        "core.cli_proxy.gitCommandFailed",
        e = String::from_utf8_lossy(&output.stderr).trim().to_string()
    ))
}

fn git_run(file: &Path, args: &[&str]) -> Result<(), String> {
    let output = Command::new("git")
        .arg("config")
        .arg("--file")
        .arg(file)
        .args(args)
        .output()
        .map_err(|err| t!("core.cli_proxy.gitUnavailable", e = err))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let message = if stderr.is_empty() {
        format!("exit status {}", output.status.code().unwrap_or(-1))
    } else {
        stderr
    };
    Err(t!("core.cli_proxy.gitCommandFailed", e = message))
}

fn git_set_values(file: &Path, key: &str, values: &[String]) -> Result<(), String> {
    let output = Command::new("git")
        .arg("config")
        .arg("--file")
        .arg(file)
        .arg("--unset-all")
        .arg(key)
        .output()
        .map_err(|err| t!("core.cli_proxy.gitUnavailable", e = err))?;
    if !output.status.success() && !matches!(output.status.code(), Some(1) | Some(5)) {
        return Err(t!(
            "core.cli_proxy.gitCommandFailed",
            e = String::from_utf8_lossy(&output.stderr).trim().to_string()
        ));
    }
    for value in values {
        git_run(file, &["--add", key, value])?;
    }
    Ok(())
}

fn read_git_values(file: &Path) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut values = BTreeMap::new();
    for key in GIT_KEYS {
        values.insert(key.to_string(), git_get_all(file, key)?);
    }
    Ok(values)
}

fn parse_key_values(content: &str, keys: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = keys
        .iter()
        .map(|key| (key.to_string(), Vec::new()))
        .collect();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        if let Some(slot) = map.get_mut(&key) {
            let value = raw_value.trim().trim_matches('"');
            if !value.is_empty() {
                slot.push(value.to_string());
            }
        }
    }
    map
}

fn edit_key_values(content: &str, keys: &[&str], values: &BTreeMap<String, Vec<String>>) -> String {
    let key_set: Vec<String> = keys.iter().map(|key| key.to_ascii_lowercase()).collect();
    let mut lines: Vec<String> = content
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                return true;
            }
            let Some((raw_key, _)) = trimmed.split_once('=') else {
                return true;
            };
            !key_set.contains(&raw_key.trim().to_ascii_lowercase())
        })
        .map(str::to_string)
        .collect();
    for key in keys {
        if let Some(entries) = values.get(*key) {
            for value in entries {
                lines.push(format!("{key}={value}"));
            }
        }
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

#[derive(Debug, Clone)]
struct DockerState {
    proxies_existed: bool,
    default_existed: bool,
    values: BTreeMap<String, Option<String>>,
}

fn read_docker_config(path: &Path) -> Result<Option<Value>, String> {
    let Some(raw) = read_text_opt(path)? else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Ok(Some(serde_json::json!({})));
    }
    let value: Value =
        serde_json::from_str(&raw).map_err(|_| t!("core.cli_proxy.invalidDockerConfig"))?;
    if !value.is_object() {
        return Err(t!("core.cli_proxy.invalidDockerConfig"));
    }
    Ok(Some(value))
}

fn write_docker_config(path: &Path, value: &Value) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|err| {
        t!(
            "core.storage.serializeFailed",
            arg0 = "config.json",
            e = err
        )
    })?;
    atomic_write_text(path, &format!("{json}\n"), false)
}

fn docker_state(config: Option<&Value>) -> Result<DockerState, String> {
    let mut values: BTreeMap<String, Option<String>> = DOCKER_KEYS
        .iter()
        .map(|key| (key.to_string(), None))
        .collect();
    let Some(config) = config else {
        return Ok(DockerState {
            proxies_existed: false,
            default_existed: false,
            values,
        });
    };
    let object = config
        .as_object()
        .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
    let Some(proxies) = object.get("proxies") else {
        return Ok(DockerState {
            proxies_existed: false,
            default_existed: false,
            values,
        });
    };
    let proxies_object = proxies
        .as_object()
        .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
    let Some(default) = proxies_object.get("default") else {
        return Ok(DockerState {
            proxies_existed: true,
            default_existed: false,
            values,
        });
    };
    let default_object = default
        .as_object()
        .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
    for key in DOCKER_KEYS {
        if let Some(value) = default_object.get(key) {
            if !value.is_null() {
                let text = value
                    .as_str()
                    .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
                values.insert(key.to_string(), Some(text.to_string()));
            }
        }
    }
    Ok(DockerState {
        proxies_existed: true,
        default_existed: true,
        values,
    })
}

fn strip_managed_block(content: &str) -> (String, Option<String>) {
    let mut before: Vec<&str> = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let mut after: Vec<&str> = Vec::new();
    let mut state = 0u8;
    for line in content.lines() {
        let trimmed = line.trim();
        if state == 0 && trimmed == BLOCK_START {
            state = 1;
            block.push(line);
            continue;
        }
        if state == 1 {
            block.push(line);
            if trimmed == BLOCK_END {
                state = 2;
            }
            continue;
        }
        if state == 2 {
            after.push(line);
        } else {
            before.push(line);
        }
    }
    if block.is_empty() || !block.iter().any(|line| line.trim() == BLOCK_END) {
        return (content.to_string(), None);
    }
    let mut remaining = before;
    remaining.extend(after);
    let mut out = remaining.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    (out, Some(block.join("\n")))
}

fn build_managed_block(flavor: ShellFlavor, url: &str) -> String {
    let mut lines = vec![BLOCK_START.to_string()];
    for key in HOMEBREW_KEYS {
        match flavor {
            ShellFlavor::Fish => lines.push(format!("set -gx {key} \"{url}\"")),
            ShellFlavor::PowerShell => lines.push(format!("$env:{key}=\"{url}\"")),
            ShellFlavor::Posix => lines.push(format!("export {key}=\"{url}\"")),
        }
    }
    lines.push(BLOCK_END.to_string());
    lines.join("\n")
}

fn block_value(block: &str, key: &str) -> Option<String> {
    for line in block.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        for prefix in [
            format!("export {key}="),
            format!("set -gx {key} "),
            format!("$env:{key}="),
        ] {
            if let Some(rest) = trimmed.strip_prefix(&prefix) {
                let value = rest.trim().trim_matches('"');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn is_proxy_export_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    ["http_proxy", "https_proxy", "all_proxy"]
        .iter()
        .any(|name| {
            lower.contains(&format!("{name}="))
                || lower.contains(&format!("{name} ="))
                || lower.contains(&format!("set -gx {name} "))
                || lower.contains(&format!("set -x {name} "))
                || lower.contains(&format!("$env:{name}"))
        })
}

fn has_homebrew_exports(content: &str) -> bool {
    content.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase();
        HOMEBREW_KEYS
            .iter()
            .any(|key| lower.contains(&key.to_ascii_lowercase()))
    })
}

pub fn terminal_env_status(shell: &ShellProfile) -> TerminalEnvStatus {
    let rc_path = shell.rc_path.clone();
    let content = rc_path
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok());
    let rc_exists = content.is_some();
    let managed_block = content
        .as_deref()
        .and_then(|text| strip_managed_block(text).1)
        .is_some();
    let has_proxy_exports = content
        .as_deref()
        .map(strip_managed_block)
        .is_some_and(|(without, _)| without.lines().any(is_proxy_export_line));
    TerminalEnvStatus {
        shell: shell.shell.clone(),
        rc_path: rc_path.map(|path| path.to_string_lossy().to_string()),
        rc_exists,
        has_proxy_exports,
        managed_block,
    }
}

fn classify(
    http: Option<&str>,
    https: Option<&str>,
    expected: &str,
    any_config: bool,
) -> CliProxyState {
    match (http, https) {
        (None, None) if !any_config => CliProxyState::Off,
        (Some(left), Some(right)) if left == expected && right == expected => CliProxyState::Synced,
        _ => CliProxyState::External,
    }
}

fn last_value(values: &BTreeMap<String, Vec<String>>, key: &str) -> Option<String> {
    values
        .get(key)
        .and_then(|entries| entries.last())
        .cloned()
        .filter(|value| !value.is_empty())
}

fn tool_status(
    home: &Path,
    shell: &ShellProfile,
    mixed_port: u16,
    ownership: &CliProxyOwnership,
    tool: &str,
) -> CliProxyStatus {
    let entry = ownership.entries.get(tool);
    let expected = expected_url(entry, mixed_port);
    let managed = entry.is_some();
    match tool {
        "git" => {
            let path = home.join(".gitconfig");
            let config_path = Some(path.to_string_lossy().to_string());
            let values = match read_git_values(&path) {
                Ok(values) => values,
                Err(err) => {
                    return CliProxyStatus {
                        id: tool.to_string(),
                        state: CliProxyState::Unsupported,
                        supported: false,
                        managed,
                        config_path,
                        http_proxy: None,
                        https_proxy: None,
                        detail: Some(err),
                    };
                }
            };
            let http = last_value(&values, "http.proxy");
            let https = last_value(&values, "https.proxy");
            let state = classify(http.as_deref(), https.as_deref(), &expected, false);
            CliProxyStatus {
                id: tool.to_string(),
                state,
                supported: true,
                managed,
                config_path,
                http_proxy: http,
                https_proxy: https,
                detail: None,
            }
        }
        "npm" => {
            let path = home.join(".npmrc");
            let config_path = Some(path.to_string_lossy().to_string());
            let content = match read_text_opt(&path) {
                Ok(content) => content.unwrap_or_default(),
                Err(err) => {
                    return CliProxyStatus {
                        id: tool.to_string(),
                        state: CliProxyState::External,
                        supported: true,
                        managed,
                        config_path,
                        http_proxy: None,
                        https_proxy: None,
                        detail: Some(err),
                    };
                }
            };
            let values = parse_key_values(&content, &NPM_KEYS);
            let http = last_value(&values, "proxy");
            let https = last_value(&values, "https-proxy");
            let state = classify(http.as_deref(), https.as_deref(), &expected, false);
            CliProxyStatus {
                id: tool.to_string(),
                state,
                supported: true,
                managed,
                config_path,
                http_proxy: http,
                https_proxy: https,
                detail: None,
            }
        }
        "docker" => {
            let path = home.join(".docker").join("config.json");
            let config_path = Some(path.to_string_lossy().to_string());
            let parsed = read_docker_config(&path);
            let (http, https, detail) = match parsed {
                Ok(config) => match docker_state(config.as_ref()) {
                    Ok(state) => (
                        state.values.get("httpProxy").cloned().flatten(),
                        state.values.get("httpsProxy").cloned().flatten(),
                        None,
                    ),
                    Err(err) => (None, None, Some(err)),
                },
                Err(err) => (None, None, Some(err)),
            };
            let state = if detail.is_some() {
                CliProxyState::External
            } else {
                classify(http.as_deref(), https.as_deref(), &expected, false)
            };
            CliProxyStatus {
                id: tool.to_string(),
                state,
                supported: true,
                managed,
                config_path,
                http_proxy: http,
                https_proxy: https,
                detail,
            }
        }
        "homebrew" => {
            let config_path = shell
                .rc_path
                .as_ref()
                .map(|path| path.to_string_lossy().to_string());
            if cfg!(target_os = "windows") || shell.rc_path.is_none() {
                return CliProxyStatus {
                    id: tool.to_string(),
                    state: CliProxyState::Unsupported,
                    supported: false,
                    managed,
                    config_path,
                    http_proxy: None,
                    https_proxy: None,
                    detail: Some(t!("core.cli_proxy.homebrewUnsupported")),
                };
            }
            let path = shell.rc_path.clone().expect("checked above");
            let content = match read_text_opt(&path) {
                Ok(content) => content.unwrap_or_default(),
                Err(err) => {
                    return CliProxyStatus {
                        id: tool.to_string(),
                        state: CliProxyState::External,
                        supported: true,
                        managed,
                        config_path,
                        http_proxy: None,
                        https_proxy: None,
                        detail: Some(err),
                    };
                }
            };
            let (without_block, block) = strip_managed_block(&content);
            let external = block.is_none() && has_homebrew_exports(&without_block);
            let (http, https) = match block.as_deref() {
                Some(block) => (
                    block_value(block, "HOMEBREW_HTTP_PROXY"),
                    block_value(block, "HOMEBREW_HTTPS_PROXY"),
                ),
                None => (None, None),
            };
            let state = if block.is_some() {
                classify(http.as_deref(), https.as_deref(), &expected, true)
            } else if external {
                CliProxyState::External
            } else {
                CliProxyState::Off
            };
            CliProxyStatus {
                id: tool.to_string(),
                state,
                supported: true,
                managed,
                config_path,
                http_proxy: http,
                https_proxy: https,
                detail: None,
            }
        }
        _ => CliProxyStatus {
            id: tool.to_string(),
            state: CliProxyState::Unsupported,
            supported: false,
            managed: false,
            config_path: None,
            http_proxy: None,
            https_proxy: None,
            detail: Some(t!("core.cli_proxy.unsupportedTool", tool = tool)),
        },
    }
}

pub fn cli_statuses(
    root: &Path,
    home: &Path,
    shell: &ShellProfile,
    mixed_port: u16,
) -> (Vec<CliProxyStatus>, Option<String>) {
    let (ownership, ownership_error) = match load_ownership(root) {
        Ok(ownership) => (ownership, None),
        Err(err) => (CliProxyOwnership::default(), Some(err)),
    };
    let statuses = TOOL_IDS
        .iter()
        .map(|tool| tool_status(home, shell, mixed_port, &ownership, tool))
        .collect();
    (statuses, ownership_error)
}

fn commit_ownership<T>(
    root: &Path,
    ownership: &mut CliProxyOwnership,
    tool: &str,
    entry: ToolOwnership,
    mutate: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let previous = ownership.entries.insert(tool.to_string(), entry);
    if let Err(err) = save_ownership(root, ownership) {
        match previous {
            Some(old) => {
                ownership.entries.insert(tool.to_string(), old);
            }
            None => {
                ownership.entries.remove(tool);
            }
        }
        return Err(err);
    }
    match mutate() {
        Ok(value) => Ok(value),
        Err(err) => {
            match previous {
                Some(old) => {
                    ownership.entries.insert(tool.to_string(), old);
                }
                None => {
                    ownership.entries.remove(tool);
                }
            }
            let _ = save_ownership(root, ownership);
            Err(err)
        }
    }
}

fn apply_git(root: &Path, home: &Path, host: &str, port: u16, url: &str) -> Result<(), String> {
    let path = home.join(".gitconfig");
    let mut ownership = load_ownership(root)?;
    let previous = match ownership.entries.get("git") {
        Some(ToolOwnership {
            previous: ToolPrevious::KeyValues { values },
            ..
        }) => values.clone(),
        _ => read_git_values(&path)?,
    };
    let raw = read_text_opt(&path)?;
    let entry = ToolOwnership {
        applied_host: host.to_string(),
        applied_port: port,
        applied_url: url.to_string(),
        previous: ToolPrevious::KeyValues { values: previous },
    };
    commit_ownership(root, &mut ownership, "git", entry, || {
        for key in GIT_KEYS {
            if let Err(err) = git_set_values(&path, key, &[url.to_string()]) {
                let _ = restore_raw_file(&path, raw);
                return Err(err);
            }
        }
        Ok(())
    })
}

fn clear_git(home: &Path, entry: &ToolOwnership) -> Result<(), String> {
    let path = home.join(".gitconfig");
    let ToolPrevious::KeyValues { values } = &entry.previous else {
        return Ok(());
    };
    let current = read_git_values(&path)?;
    let matches = GIT_KEYS.iter().all(|key| {
        current.get(*key).map(|entries| entries.as_slice())
            == Some(std::slice::from_ref(&entry.applied_url))
    });
    if !matches {
        return Ok(());
    }
    let raw = read_text_opt(&path)?;
    for key in GIT_KEYS {
        let restored = values.get(key).cloned().unwrap_or_default();
        if let Err(err) = git_set_values(&path, key, &restored) {
            let _ = restore_raw_file(&path, raw);
            return Err(err);
        }
    }
    Ok(())
}

fn apply_npm(root: &Path, home: &Path, host: &str, port: u16, url: &str) -> Result<(), String> {
    let path = home.join(".npmrc");
    let content = read_text_opt(&path)?.unwrap_or_default();
    let mut ownership = load_ownership(root)?;
    let previous = match ownership.entries.get("npm") {
        Some(ToolOwnership {
            previous: ToolPrevious::KeyValues { values },
            ..
        }) => values.clone(),
        _ => parse_key_values(&content, &NPM_KEYS),
    };
    let entry = ToolOwnership {
        applied_host: host.to_string(),
        applied_port: port,
        applied_url: url.to_string(),
        previous: ToolPrevious::KeyValues { values: previous },
    };
    commit_ownership(root, &mut ownership, "npm", entry, || {
        let next_values: BTreeMap<String, Vec<String>> = NPM_KEYS
            .iter()
            .map(|key| (key.to_string(), vec![url.to_string()]))
            .collect();
        let next = edit_key_values(&content, &NPM_KEYS, &next_values);
        atomic_write_text(&path, &next, false)
    })
}

fn clear_npm(home: &Path, entry: &ToolOwnership) -> Result<(), String> {
    let path = home.join(".npmrc");
    let ToolPrevious::KeyValues { values } = &entry.previous else {
        return Ok(());
    };
    let content = read_text_opt(&path)?.unwrap_or_default();
    let current = parse_key_values(&content, &NPM_KEYS);
    let matches = NPM_KEYS.iter().all(|key| {
        current.get(*key).map(|entries| entries.as_slice())
            == Some(std::slice::from_ref(&entry.applied_url))
    });
    if !matches {
        return Ok(());
    }
    let next = edit_key_values(&content, &NPM_KEYS, values);
    atomic_write_text(&path, &next, false)
}

fn apply_docker(root: &Path, home: &Path, host: &str, port: u16, url: &str) -> Result<(), String> {
    let path = home.join(".docker").join("config.json");
    let existing = read_docker_config(&path)?;
    let mut ownership = load_ownership(root)?;
    let previous = match ownership.entries.get("docker") {
        Some(ToolOwnership {
            previous:
                ToolPrevious::Docker {
                    default_existed,
                    proxies_existed,
                    values,
                },
            ..
        }) => (*default_existed, *proxies_existed, values.clone()),
        _ => {
            let state = docker_state(existing.as_ref())?;
            (state.default_existed, state.proxies_existed, state.values)
        }
    };
    let entry = ToolOwnership {
        applied_host: host.to_string(),
        applied_port: port,
        applied_url: url.to_string(),
        previous: ToolPrevious::Docker {
            default_existed: previous.0,
            proxies_existed: previous.1,
            values: previous.2,
        },
    };
    commit_ownership(root, &mut ownership, "docker", entry, || {
        let mut config = existing.clone().unwrap_or_else(|| serde_json::json!({}));
        let object = config
            .as_object_mut()
            .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
        let proxies = object
            .entry("proxies")
            .or_insert_with(|| serde_json::json!({}));
        let proxies_object = proxies
            .as_object_mut()
            .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
        let default = proxies_object
            .entry("default")
            .or_insert_with(|| serde_json::json!({}));
        let default_object = default
            .as_object_mut()
            .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
        for key in DOCKER_KEYS {
            default_object.insert(key.to_string(), Value::String(url.to_string()));
        }
        write_docker_config(&path, &config)
    })
}

fn clear_docker(home: &Path, entry: &ToolOwnership) -> Result<(), String> {
    let path = home.join(".docker").join("config.json");
    let ToolPrevious::Docker {
        default_existed,
        proxies_existed,
        values,
    } = &entry.previous
    else {
        return Ok(());
    };
    let existing = read_docker_config(&path)?;
    let Some(mut config) = existing else {
        return Ok(());
    };
    let current = docker_state(Some(&config))?;
    let matches = DOCKER_KEYS.iter().all(|key| {
        current.values.get(*key).and_then(|value| value.as_deref())
            == Some(entry.applied_url.as_str())
    });
    if !matches {
        return Ok(());
    }
    let object = config
        .as_object_mut()
        .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
    {
        let proxies = object
            .get_mut("proxies")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
        {
            let default = proxies
                .get_mut("default")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| t!("core.cli_proxy.invalidDockerConfig"))?;
            for key in DOCKER_KEYS {
                match values.get(key).and_then(|value| value.as_deref()) {
                    Some(previous) => {
                        default.insert(key.to_string(), Value::String(previous.to_string()));
                    }
                    None => {
                        default.remove(key);
                    }
                }
            }
        }
        if !default_existed {
            let empty = proxies
                .get("default")
                .and_then(Value::as_object)
                .is_some_and(|map| map.is_empty());
            if empty {
                proxies.remove("default");
            }
        }
    }
    if !proxies_existed {
        let empty = object
            .get("proxies")
            .and_then(Value::as_object)
            .is_some_and(|map| map.is_empty());
        if empty {
            object.remove("proxies");
        }
    }
    write_docker_config(&path, &config)
}

fn homebrew_rc_path(shell: &ShellProfile) -> Result<PathBuf, String> {
    if cfg!(target_os = "windows") {
        return Err(t!("core.cli_proxy.homebrewUnsupported"));
    }
    shell
        .rc_path
        .clone()
        .ok_or_else(|| t!("core.cli_proxy.homebrewUnsupported"))
}

fn apply_homebrew(
    root: &Path,
    shell: &ShellProfile,
    host: &str,
    port: u16,
    url: &str,
) -> Result<(), String> {
    let path = homebrew_rc_path(shell)?;
    let content = read_text_opt(&path)?.unwrap_or_default();
    let (base, _) = strip_managed_block(&content);
    let mut ownership = load_ownership(root)?;
    let entry = ToolOwnership {
        applied_host: host.to_string(),
        applied_port: port,
        applied_url: url.to_string(),
        previous: ToolPrevious::Block {
            rc_path: path.to_string_lossy().to_string(),
        },
    };
    commit_ownership(root, &mut ownership, "homebrew", entry, || {
        let block = build_managed_block(shell.flavor, url);
        let mut next = base.clone();
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&block);
        next.push('\n');
        atomic_write_text(&path, &next, false)
    })
}

fn clear_homebrew(entry: &ToolOwnership) -> Result<(), String> {
    let ToolPrevious::Block { rc_path } = &entry.previous else {
        return Ok(());
    };
    let path = PathBuf::from(rc_path);
    let content = read_text_opt(&path)?.unwrap_or_default();
    let (base, block) = strip_managed_block(&content);
    let Some(block) = block else {
        return Ok(());
    };
    let matches = HOMEBREW_KEYS
        .iter()
        .all(|key| block_value(&block, key).as_deref() == Some(entry.applied_url.as_str()));
    if !matches {
        return Ok(());
    }
    atomic_write_text(&path, &base, false)
}

pub fn apply_cli_proxy(
    root: &Path,
    home: &Path,
    shell: &ShellProfile,
    tool: &str,
    host: &str,
    port: u16,
) -> Result<(), String> {
    if !TOOL_IDS.contains(&tool) {
        return Err(t!("core.cli_proxy.unsupportedTool", tool = tool));
    }
    if port == 0 {
        return Err(t!("core.cli_proxy.invalidPort"));
    }
    let host = normalize_proxy_host(host)?;
    let url = proxy_url(&host, port);
    match tool {
        "git" => apply_git(root, home, &host, port, &url),
        "npm" => apply_npm(root, home, &host, port, &url),
        "docker" => apply_docker(root, home, &host, port, &url),
        "homebrew" => apply_homebrew(root, shell, &host, port, &url),
        _ => unreachable!("tool allowlist checked above"),
    }
}

pub fn clear_cli_proxy(root: &Path, home: &Path, tool: &str) -> Result<(), String> {
    if !TOOL_IDS.contains(&tool) {
        return Err(t!("core.cli_proxy.unsupportedTool", tool = tool));
    }
    let mut ownership = load_ownership(root)?;
    let Some(entry) = ownership.entries.get(tool).cloned() else {
        return Ok(());
    };
    match tool {
        "git" => clear_git(home, &entry)?,
        "npm" => clear_npm(home, &entry)?,
        "docker" => clear_docker(home, &entry)?,
        "homebrew" => clear_homebrew(&entry)?,
        _ => unreachable!("tool allowlist checked above"),
    }
    ownership.entries.remove(tool);
    save_ownership(root, &ownership)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vanta-cli-proxy-{label}-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn git_available() -> bool {
        Command::new("git")
            .arg("--version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }

    #[test]
    fn normalizes_hosts_and_builds_urls() {
        assert_eq!(normalize_proxy_host("127.0.0.1").unwrap(), "127.0.0.1");
        assert_eq!(normalize_proxy_host("LOCALHOST").unwrap(), "localhost");
        assert_eq!(normalize_proxy_host("::1").unwrap(), "::1");
        assert!(normalize_proxy_host("evil.com; rm -rf /").is_err());
        assert!(normalize_proxy_host("127.0.0.1\n").is_err());
        assert_eq!(proxy_url("127.0.0.1", 7890), "http://127.0.0.1:7890");
        assert_eq!(proxy_url("::1", 7890), "http://[::1]:7890");
    }

    #[test]
    fn npm_sync_and_clear_restore_previous_values() {
        let root = temp_dir("npm-root");
        let home = temp_dir("npm-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        fs::write(
            home.join(".npmrc"),
            "registry=https://registry.npmjs.org/\nproxy=http://old:1\n",
        )
        .unwrap();

        apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 7899).unwrap();
        let content = fs::read_to_string(home.join(".npmrc")).unwrap();
        assert!(content.contains("registry=https://registry.npmjs.org/"));
        assert!(content.contains("proxy=http://127.0.0.1:7899"));
        assert!(content.contains("https-proxy=http://127.0.0.1:7899"));

        let (statuses, _) = cli_statuses(&root, &home, &shell, 7899);
        let npm = statuses.iter().find(|item| item.id == "npm").unwrap();
        assert_eq!(npm.state, CliProxyState::Synced);
        assert!(npm.managed);

        clear_cli_proxy(&root, &home, "npm").unwrap();
        let restored = fs::read_to_string(home.join(".npmrc")).unwrap();
        assert!(restored.contains("registry=https://registry.npmjs.org/"));
        assert!(restored.contains("proxy=http://old:1"));
        assert!(!restored.contains("https-proxy="));

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn clear_does_not_clobber_external_edits() {
        let root = temp_dir("npm-ext-root");
        let home = temp_dir("npm-ext-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);

        apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 7899).unwrap();
        fs::write(home.join(".npmrc"), "proxy=http://user:2\n").unwrap();

        clear_cli_proxy(&root, &home, "npm").unwrap();
        assert_eq!(
            fs::read_to_string(home.join(".npmrc")).unwrap(),
            "proxy=http://user:2\n"
        );
        let (statuses, _) = cli_statuses(&root, &home, &shell, 7899);
        let npm = statuses.iter().find(|item| item.id == "npm").unwrap();
        assert_eq!(npm.state, CliProxyState::External);
        assert!(!npm.managed);

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn docker_sync_preserves_unrelated_fields_and_clears_back() {
        let root = temp_dir("docker-root");
        let home = temp_dir("docker-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        fs::create_dir_all(home.join(".docker")).unwrap();
        fs::write(
            home.join(".docker").join("config.json"),
            r#"{"auths":{"example":"token"},"proxies":{"default":{"noProxy":"localhost"}}}"#,
        )
        .unwrap();

        apply_cli_proxy(&root, &home, &shell, "docker", "127.0.0.1", 7899).unwrap();
        apply_cli_proxy(&root, &home, &shell, "docker", "127.0.0.1", 7900).unwrap();
        let applied: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".docker").join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(applied["auths"]["example"], "token");
        assert_eq!(applied["proxies"]["default"]["noProxy"], "localhost");
        assert_eq!(
            applied["proxies"]["default"]["httpProxy"],
            "http://127.0.0.1:7900"
        );

        clear_cli_proxy(&root, &home, "docker").unwrap();
        let cleared: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".docker").join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(cleared["auths"]["example"], "token");
        assert_eq!(cleared["proxies"]["default"]["noProxy"], "localhost");
        assert!(cleared["proxies"]["default"].get("httpProxy").is_none());

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn docker_invalid_json_is_reported_and_never_overwritten() {
        let root = temp_dir("docker-bad-root");
        let home = temp_dir("docker-bad-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        fs::create_dir_all(home.join(".docker")).unwrap();
        let path = home.join(".docker").join("config.json");
        fs::write(&path, "{ invalid").unwrap();

        assert!(apply_cli_proxy(&root, &home, &shell, "docker", "127.0.0.1", 7899).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ invalid");
        let (statuses, _) = cli_statuses(&root, &home, &shell, 7899);
        let docker = statuses.iter().find(|item| item.id == "docker").unwrap();
        assert_eq!(docker.state, CliProxyState::External);
        assert!(docker.detail.is_some());

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn homebrew_managed_block_round_trips_and_terminal_detects_it() {
        if cfg!(target_os = "windows") {
            return;
        }
        let root = temp_dir("brew-root");
        let home = temp_dir("brew-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        fs::write(home.join(".zshrc"), "export PATH=/opt/homebrew/bin:$PATH\n").unwrap();

        apply_cli_proxy(&root, &home, &shell, "homebrew", "127.0.0.1", 7899).unwrap();
        let content = fs::read_to_string(home.join(".zshrc")).unwrap();
        assert!(content.contains("export PATH=/opt/homebrew/bin:$PATH"));
        assert!(content.contains(BLOCK_START));
        assert!(content.contains("HOMEBREW_HTTP_PROXY=\"http://127.0.0.1:7899\""));

        let terminal = terminal_env_status(&shell);
        assert!(terminal.managed_block);
        assert!(!terminal.has_proxy_exports);

        let (statuses, _) = cli_statuses(&root, &home, &shell, 7899);
        let brew = statuses.iter().find(|item| item.id == "homebrew").unwrap();
        assert_eq!(brew.state, CliProxyState::Synced);
        assert!(brew.managed);

        clear_cli_proxy(&root, &home, "homebrew").unwrap();
        assert_eq!(
            fs::read_to_string(home.join(".zshrc")).unwrap(),
            "export PATH=/opt/homebrew/bin:$PATH\n"
        );
        assert!(!terminal_env_status(&shell).managed_block);

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn terminal_detects_existing_proxy_exports_and_brew_syntax() {
        let home = temp_dir("terminal");
        let shell = ShellProfile::from_shell_name("fish", &home);
        let rc = home.join(".config").join("fish").join("config.fish");
        fs::create_dir_all(rc.parent().unwrap()).unwrap();
        fs::write(&rc, "set -gx https_proxy http://127.0.0.1:7890\n").unwrap();
        let terminal = terminal_env_status(&shell);
        assert_eq!(terminal.shell, "fish");
        assert!(terminal.rc_exists);
        assert!(terminal.has_proxy_exports);
        assert!(!terminal.managed_block);

        if !cfg!(target_os = "windows") {
            let root = temp_dir("terminal-root");
            apply_cli_proxy(&root, &home, &shell, "homebrew", "127.0.0.1", 7899).unwrap();
            let content = fs::read_to_string(&rc).unwrap();
            assert!(content.contains("set -gx HOMEBREW_HTTP_PROXY \"http://127.0.0.1:7899\""));
            let _ = fs::remove_dir_all(root);
        }
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn git_sync_and_clear_restore_previous_config() {
        if !git_available() {
            return;
        }
        let root = temp_dir("git-root");
        let home = temp_dir("git-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        let file = home.join(".gitconfig");
        git_run(&file, &["--add", "user.name", "Vanta"]).unwrap();
        git_run(&file, &["--add", "http.proxy", "http://old:1"]).unwrap();

        apply_cli_proxy(&root, &home, &shell, "git", "127.0.0.1", 7899).unwrap();
        apply_cli_proxy(&root, &home, &shell, "git", "127.0.0.1", 7900).unwrap();
        assert_eq!(
            git_get_all(&file, "http.proxy").unwrap(),
            vec!["http://127.0.0.1:7900".to_string()]
        );
        assert_eq!(
            git_get_all(&file, "https.proxy").unwrap(),
            vec!["http://127.0.0.1:7900".to_string()]
        );
        let (statuses, _) = cli_statuses(&root, &home, &shell, 7900);
        let git = statuses.iter().find(|item| item.id == "git").unwrap();
        assert_eq!(git.state, CliProxyState::Synced);
        assert!(git.managed);

        clear_cli_proxy(&root, &home, "git").unwrap();
        assert_eq!(
            git_get_all(&file, "http.proxy").unwrap(),
            vec!["http://old:1".to_string()]
        );
        assert!(git_get_all(&file, "https.proxy").unwrap().is_empty());
        assert_eq!(git_get_all(&file, "user.name").unwrap(), vec!["Vanta"]);

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn ownership_file_is_removed_after_clear() {
        let root = temp_dir("owner-root");
        let home = temp_dir("owner-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 7899).unwrap();
        apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 7900).unwrap();
        let path = owner_file_path(&root);
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let ownership = load_ownership(&root).unwrap();
        assert!(ownership.entries.contains_key("npm"));
        clear_cli_proxy(&root, &home, "npm").unwrap();
        assert!(!path.exists());
        let mut backup = path.clone().into_os_string();
        backup.push(".bak");
        assert!(!Path::new(&backup).exists());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn rejects_zero_port() {
        let root = temp_dir("port-root");
        let home = temp_dir("port-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        assert!(apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 0).is_err());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn reapply_preserves_original_previous_snapshot() {
        let root = temp_dir("reapply-root");
        let home = temp_dir("reapply-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        fs::write(home.join(".npmrc"), "proxy=http://old:1\n").unwrap();

        apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 7899).unwrap();
        apply_cli_proxy(&root, &home, &shell, "npm", "127.0.0.1", 7900).unwrap();
        let (statuses, _) = cli_statuses(&root, &home, &shell, 7900);
        let npm = statuses.iter().find(|item| item.id == "npm").unwrap();
        assert_eq!(npm.state, CliProxyState::Synced);
        assert_eq!(npm.http_proxy.as_deref(), Some("http://127.0.0.1:7900"));

        clear_cli_proxy(&root, &home, "npm").unwrap();
        let restored = fs::read_to_string(home.join(".npmrc")).unwrap();
        assert!(restored.contains("proxy=http://old:1"));
        assert!(!restored.contains("http://127.0.0.1"));
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn docker_clear_keeps_ownership_when_config_is_invalid() {
        let root = temp_dir("docker-clear-root");
        let home = temp_dir("docker-clear-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        let path = home.join(".docker").join("config.json");

        apply_cli_proxy(&root, &home, &shell, "docker", "127.0.0.1", 7899).unwrap();
        fs::write(&path, "{ broken").unwrap();
        assert!(clear_cli_proxy(&root, &home, "docker").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
        assert!(load_ownership(&root)
            .unwrap()
            .entries
            .contains_key("docker"));

        fs::write(
            &path,
            r#"{"proxies":{"default":{"httpProxy":"http://127.0.0.1:7899","httpsProxy":"http://127.0.0.1:7899"}}}"#,
        )
        .unwrap();
        clear_cli_proxy(&root, &home, "docker").unwrap();
        let cleared: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(cleared.get("proxies").is_none());
        assert!(!load_ownership(&root)
            .unwrap()
            .entries
            .contains_key("docker"));

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn homebrew_clear_targets_recorded_rc_file() {
        if cfg!(target_os = "windows") {
            return;
        }
        let root = temp_dir("brew-path-root");
        let home = temp_dir("brew-path-home");
        let zsh = ShellProfile::from_shell_name("zsh", &home);
        fs::write(home.join(".zshrc"), "export PATH=/bin\n").unwrap();
        fs::write(home.join(".bashrc"), "export PATH=/bin\n").unwrap();

        apply_cli_proxy(&root, &home, &zsh, "homebrew", "127.0.0.1", 7899).unwrap();
        assert!(fs::read_to_string(home.join(".zshrc"))
            .unwrap()
            .contains(BLOCK_START));
        clear_cli_proxy(&root, &home, "homebrew").unwrap();
        assert_eq!(
            fs::read_to_string(home.join(".zshrc")).unwrap(),
            "export PATH=/bin\n"
        );
        assert_eq!(
            fs::read_to_string(home.join(".bashrc")).unwrap(),
            "export PATH=/bin\n"
        );
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn corrupt_ownership_is_surfaced_in_status() {
        let root = temp_dir("corrupt-owner-root");
        let home = temp_dir("corrupt-owner-home");
        let shell = ShellProfile::from_shell_name("zsh", &home);
        fs::write(owner_file_path(&root), "{ broken").unwrap();
        let (_, ownership_error) = cli_statuses(&root, &home, &shell, 7899);
        assert!(ownership_error.is_some());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(home);
    }
}
