#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "${ROOT_DIR}"

pnpm fetch:mihomo
cargo check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D clippy::await_holding_lock
REQUIRE_MIHOMO_TESTS=1 RUSTFLAGS="-D warnings" cargo test --manifest-path src-tauri/Cargo.toml
RUSTFLAGS="-D warnings" cargo check --release --all-targets --manifest-path src-tauri/Cargo.toml
