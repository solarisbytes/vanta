#!/usr/bin/env bash
set -euo pipefail

# Build the Tauri bundle for the current platform.
# Auto-loads the local updater signing key from `.tauri/` when the environment
# does not already provide one (CI injects TAURI_SIGNING_PRIVATE_KEY secrets).
# Usage: ./scripts/tauri-build.sh [extra tauri build args...]

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "${ROOT_DIR}"

# Keep build-machine paths out of compiled binaries. `strip = true` removes
# symbols but not runtime strings such as panic locations, so remap them at
# compile time. Cargo's encoded form handles paths containing spaces safely.
append_rustflag() {
  if [ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]; then
    CARGO_ENCODED_RUSTFLAGS+=$'\x1f'"$1"
  else
    CARGO_ENCODED_RUSTFLAGS="$1"
  fi
}

add_remap() {
  local from="${1%/}"
  if [ -n "${from}" ]; then
    append_rustflag "--remap-path-prefix=${from}=$2"
  fi
}

# Preserve caller-supplied flags while converting RUSTFLAGS to Cargo's encoded
# form. Cargo rejects RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS being set together.
if [ -n "${RUSTFLAGS:-}" ]; then
  read -r -a caller_rustflags <<< "${RUSTFLAGS}"
  for flag in "${caller_rustflags[@]}"; do
    append_rustflag "${flag}"
  done
  unset RUSTFLAGS
fi

# Add more specific prefixes before the home directory mapping.
add_remap "${ROOT_DIR}" /build/vanta
if [ -n "${CARGO_HOME:-}" ]; then
  add_remap "${CARGO_HOME}" /build/cargo-home
fi
if [ -n "${RUSTUP_HOME:-}" ]; then
  add_remap "${RUSTUP_HOME}" /build/rustup-home
fi
if [ -n "${TMPDIR:-}" ]; then
  add_remap "${TMPDIR}" /build/tmp
fi
if [ -n "${HOME:-}" ]; then
  add_remap "${HOME}" /build/home
fi
export CARGO_ENCODED_RUSTFLAGS

KEY_FILE="${ROOT_DIR}/.tauri/vanta-updater.key"
PASSWORD_FILE="${ROOT_DIR}/.tauri/vanta-updater.password"

if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ] && [ -f "${KEY_FILE}" ]; then
  TAURI_SIGNING_PRIVATE_KEY="$(cat "${KEY_FILE}")"
  export TAURI_SIGNING_PRIVATE_KEY
  echo "Using updater signing key from ${KEY_FILE#"${ROOT_DIR}"/}"
fi

if [ -z "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" ] && [ -f "${PASSWORD_FILE}" ]; then
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$(cat "${PASSWORD_FILE}")"
  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD
fi

# Local bundles default to a `-dev` suffix so they are distinguishable from
# official releases in the UI and bundle metadata; set VANTA_VERSION_SUFFIX= to
# build an unsuffixed release locally.
VANTA_VERSION_SUFFIX="${VANTA_VERSION_SUFFIX--dev}"
export VANTA_VERSION_SUFFIX

CONFIG_ARGS=()
if [ -n "${VANTA_VERSION_SUFFIX}" ]; then
  BASE_VERSION="$(node -p "require('./src-tauri/tauri.conf.json').version")"
  CONFIG_ARGS=(--config "{\"version\":\"${BASE_VERSION}${VANTA_VERSION_SUFFIX}\"}")
fi

bash ./scripts/fetch-mihomo.sh
if [ "${#CONFIG_ARGS[@]}" -gt 0 ]; then
  pnpm tauri build "${CONFIG_ARGS[@]}" "$@"
else
  pnpm tauri build "$@"
fi
