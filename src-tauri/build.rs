use std::fs::File;
use std::io::Read;
use std::path::Path;

/// SHA-256 of a file as lowercase hex, or `None` if it cannot be read.
fn sha256_hex(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

fn main() {
    // Debug and local builds carry a `-dev` suffix so they are distinguishable from
    // official release builds. `VANTA_VERSION_SUFFIX` can override the default.
    println!("cargo:rerun-if-env-changed=VANTA_VERSION_SUFFIX");
    let default_suffix = if std::env::var("PROFILE").as_deref() == Ok("debug") {
        "-dev"
    } else {
        ""
    };
    let version_suffix = std::env::var("VANTA_VERSION_SUFFIX")
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|_| default_suffix.to_string());
    println!("cargo:rustc-env=VANTA_VERSION_SUFFIX={version_suffix}");

    // Forward the optional built-in Google Drive OAuth client to rustc as
    // compile-time `env!` values (empty when unset). Routing them through
    // `cargo:rustc-env` makes Cargo rebuild the crate when they change, which
    // plain `option_env!` does not.
    for key in ["VANTA_GDRIVE_CLIENT_ID", "VANTA_GDRIVE_CLIENT_SECRET"] {
        println!("cargo:rerun-if-env-changed={key}");
        let value = std::env::var(key).unwrap_or_default();
        println!("cargo:rustc-env={key}={}", value.replace(['\r', '\n'], ""));
    }

    // Compile-time pin of the Apple Developer Team allowed to sign the helper
    // binary handed to the privileged installer. The runtime never reads a
    // team id from the environment; an empty value disables the signature
    // trust path entirely (fail-closed).
    println!("cargo:rerun-if-env-changed=VANTA_APPLE_TEAM_ID");
    println!("cargo:rerun-if-env-changed=APPLE_TEAM_ID");
    let team = std::env::var("VANTA_APPLE_TEAM_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| std::env::var("APPLE_TEAM_ID").ok())
        .unwrap_or_default();
    println!(
        "cargo:rustc-env=VANTA_APPLE_TEAM_ID={}",
        team.trim().replace(['\r', '\n'], "")
    );

    // Pin the SHA-256 of the bundled Mihomo sidecar at build time. The service
    // installer refuses to promote a bundled core whose bytes don't match this
    // hash, so a post-build replacement of the sidecar cannot become root.
    let target = std::env::var("TARGET").unwrap_or_default();
    let bundled = Path::new("binaries").join(format!("mihomo-{target}"));
    println!("cargo:rerun-if-changed={}", bundled.display());
    let bundled_sha = if bundled.is_file() {
        match sha256_hex(&bundled) {
            Some(hash) => hash,
            None => {
                println!(
                    "cargo:warning=could not read bundled mihomo sidecar {}; bundled core fallback disabled",
                    bundled.display()
                );
                String::new()
            }
        }
    } else {
        println!(
            "cargo:warning=bundled mihomo sidecar {} not found; bundled core fallback disabled",
            bundled.display()
        );
        String::new()
    };
    println!("cargo:rustc-env=VANTA_BUNDLED_CORE_SHA256={bundled_sha}");

    tauri_build::build()
}
