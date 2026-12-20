fn main() {
    // Forward the optional built-in Google Drive OAuth client to rustc as
    // compile-time `env!` values (empty when unset). Routing them through
    // `cargo:rustc-env` makes Cargo rebuild the crate when they change, which
    // plain `option_env!` does not.
    for key in ["VANTA_GDRIVE_CLIENT_ID", "VANTA_GDRIVE_CLIENT_SECRET"] {
        println!("cargo:rerun-if-env-changed={key}");
        let value = std::env::var(key).unwrap_or_default();
        println!("cargo:rustc-env={key}={}", value.replace(['\r', '\n'], ""));
    }
    tauri_build::build()
}
