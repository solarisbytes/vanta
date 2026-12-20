#!/usr/bin/env bash
set -euo pipefail

# Build the Tauri bundle for the current platform.
# Auto-loads the local updater signing key from `.tauri/` when the environment
# does not already provide one (CI injects TAURI_SIGNING_PRIVATE_KEY secrets).
# Usage: ./scripts/tauri-build.sh [extra tauri build args...]

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "${ROOT_DIR}"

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

bash ./scripts/fetch-mihomo.sh
pnpm tauri build "$@"
