//! Cross-platform Launch-at-Login manager (macOS LaunchAgent plist).

#[cfg(target_os = "macos")]
use crate::t;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub const AUTOSTART_LABEL: &str = "io.github.solarisbytes.vanta";

#[cfg(target_os = "macos")]
fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(target_os = "macos")]
pub fn build_launch_agent_plist(exe_path: &str, silent: bool) -> String {
    let exe_escaped = xml_escape(exe_path);
    let silent_arg = if silent {
        "\n    <string>--silent</string>"
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{AUTOSTART_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe_escaped}</string>{silent_arg}
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
</dict>
</plist>
"#
    )
}

#[cfg(target_os = "macos")]
fn plist_path() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| t!("platform.autostart.homeEnvMissing"))?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{AUTOSTART_LABEL}.plist")))
}

pub fn set_autostart(enabled: bool, silent: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let path = plist_path()?;
        if !enabled {
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| t!("platform.autostart.removeAutostartConfigFailed", e = e))?;
            }
            return Ok(());
        }

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| t!("platform.autostart.createLaunchAgentsDirFailed", e = e))?;
        }

        let exe = std::env::current_exe()
            .map_err(|e| t!("platform.autostart.currentAppPathFailed", e = e))?;
        let plist = build_launch_agent_plist(&exe.to_string_lossy(), silent);
        std::fs::write(&path, plist)
            .map_err(|e| t!("platform.autostart.writeAutostartConfigFailed", e = e))?;
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (enabled, silent);
        Ok(())
    }
}

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "macos")]
    {
        plist_path().map(|p| p.exists()).unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn builds_launch_agent_plist_with_and_without_silent() {
        let normal =
            build_launch_agent_plist("/Applications/Vanta.app/Contents/MacOS/Vanta", false);
        assert!(normal.contains("<string>/Applications/Vanta.app/Contents/MacOS/Vanta</string>"));
        assert!(!normal.contains("--silent"));

        let silent = build_launch_agent_plist("/Applications/Vanta.app/Contents/MacOS/Vanta", true);
        assert!(silent.contains("<string>--silent</string>"));
    }
}
