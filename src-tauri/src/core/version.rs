use semver::Version;

/// Base semantic version from `Cargo.toml`, without any build suffix.
pub const BASE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Build suffix injected by `build.rs`: `-dev` for debug/local builds, empty for release builds.
pub const VERSION_SUFFIX: &str = env!("VANTA_VERSION_SUFFIX");

/// Display version shown in the UI, logs, and backups, including the build suffix.
pub fn app_version() -> String {
    format!("{BASE_VERSION}{VERSION_SUFFIX}")
}

/// Matches `tauri-plugin-updater`'s default comparator (semver `>`), so the status
/// shown in the UI agrees with what the updater actually offers.
pub fn is_newer_app_version(candidate: &str, current: &Version) -> bool {
    Version::parse(candidate.trim().trim_start_matches('v'))
        .is_ok_and(|candidate| candidate > *current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_version_appends_build_suffix() {
        assert_eq!(app_version(), format!("{BASE_VERSION}{VERSION_SUFFIX}"));
        if cfg!(debug_assertions) && std::env::var_os("VANTA_VERSION_SUFFIX").is_none() {
            assert_eq!(VERSION_SUFFIX, "-dev");
        }
    }

    #[test]
    fn newer_app_version_uses_semver_ordering() {
        let release = Version::parse("0.7.0").unwrap();
        let dev = Version::parse("0.7.0-dev").unwrap();

        assert!(is_newer_app_version("0.7.0", &dev));
        assert!(!is_newer_app_version("0.7.0", &release));
        assert!(!is_newer_app_version("0.6.9", &dev));
        assert!(is_newer_app_version("v0.8.0", &release));
        assert!(!is_newer_app_version("not-a-version", &release));
    }
}
