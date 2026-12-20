#!/usr/bin/env bash
set -euo pipefail

# Install the locally built release bundle into /Applications (or $INSTALL_DIR).
# Expects `pnpm tauri:build` to have produced the .app bundle.
# Usage: ./scripts/install-local.sh

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
BUILT_APP="${ROOT_DIR}/src-tauri/target/release/bundle/macos/Vanta.app"
INSTALL_DIR="${INSTALL_DIR:-/Applications}"
INSTALLED_APP="${INSTALL_DIR}/Vanta.app"
OPEN_AFTER_INSTALL="${OPEN_AFTER_INSTALL:-1}"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "Local install is only supported on macOS." >&2
  exit 1
fi

if [ ! -d "${BUILT_APP}" ]; then
  echo "Built app not found: ${BUILT_APP}" >&2
  echo "Run 'pnpm tauri:build' first." >&2
  exit 1
fi

mkdir -p "${INSTALL_DIR}"
if [ ! -w "${INSTALL_DIR}" ]; then
  echo "Cannot write to ${INSTALL_DIR}." >&2
  echo "Retry with a writable directory, e.g. INSTALL_DIR=\"${HOME}/Applications\" pnpm install:local" >&2
  exit 1
fi

# Ask the installed copy to quit gracefully so it can restore the system proxy
# and stop its managed Mihomo process before the bundle is replaced.
is_running() {
  pgrep -f "${INSTALLED_APP}/Contents/MacOS/" >/dev/null 2>&1
}

if is_running; then
  echo "Quitting running ${INSTALLED_APP}..."
  osascript -e 'tell application id "io.github.solarisbytes.vanta" to quit' >/dev/null 2>&1 || true
  for _ in $(seq 1 20); do
    is_running || break
    sleep 0.25
  done
  if is_running; then
    echo "${INSTALLED_APP} is still running. Quit Vanta from the menu bar and retry." >&2
    exit 1
  fi
fi

STAGE_DIR="$(mktemp -d "${INSTALL_DIR}/.vanta-install.XXXXXX")"
cleanup() {
  rm -rf "${STAGE_DIR}"
}
trap cleanup EXIT

# ditto preserves permissions, code signatures and extended attributes.
ditto "${BUILT_APP}" "${STAGE_DIR}/Vanta.app"

if [ -d "${INSTALLED_APP}" ]; then
  mv "${INSTALLED_APP}" "${STAGE_DIR}/Vanta.app.old"
fi

if ! mv "${STAGE_DIR}/Vanta.app" "${INSTALLED_APP}"; then
  if [ -d "${STAGE_DIR}/Vanta.app.old" ]; then
    mv "${STAGE_DIR}/Vanta.app.old" "${INSTALLED_APP}"
  fi
  echo "Failed to install ${INSTALLED_APP}; previous version restored." >&2
  exit 1
fi

echo "Installed ${INSTALLED_APP}"

if [ "${OPEN_AFTER_INSTALL}" = "1" ]; then
  open "${INSTALLED_APP}"
fi
