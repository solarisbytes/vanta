#!/usr/bin/env bash
set -euo pipefail

# Install a GitHub Release build of Vanta on macOS.
# Downloads via the `gh` CLI when available, otherwise via `curl` (set GITHUB_TOKEN for
# private repositories).
# Usage: ./scripts/install-release.sh [version]   # e.g. v0.3.1, default: latest release
# Env:
#   INSTALL_DIR        target directory (default: /Applications)
#   OPEN_AFTER_INSTALL 1 to launch after install (default: 1)
#   VANTA_REPO         GitHub repo (default: solarisbytes/vanta)
#   GITHUB_TOKEN       token used by the curl fallback (not needed when `gh` is logged in)
#   VANTA_ASSET_DIR    use already-downloaded release assets instead of downloading

REPO="${VANTA_REPO:-solarisbytes/vanta}"
VERSION="${1:-latest}"
INSTALL_DIR="${INSTALL_DIR:-/Applications}"
INSTALLED_APP="${INSTALL_DIR}/Vanta.app"
OPEN_AFTER_INSTALL="${OPEN_AFTER_INSTALL:-1}"
ASSET_DIR="${VANTA_ASSET_DIR:-}"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "This installer only supports macOS." >&2
  echo "Linux/Windows: download the release asset from https://github.com/${REPO}/releases" >&2
  exit 1
fi

ARCH="$(uname -m)"
case "$ARCH" in
  arm64)
    ASSET_ARCH="aarch64"
    ;;
  x86_64)
    ASSET_ARCH="x64"
    ;;
  *)
    echo "Unsupported architecture: ${ARCH}" >&2
    exit 1
    ;;
esac

TOKEN="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
HAVE_GH=false
if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
  HAVE_GH=true
fi

# Show download progress on an interactive terminal, stay quiet when output is piped
# to a log (a silent multi-minute download looks like a hang).
CURL_PROGRESS=(--no-progress-meter)
if [ -t 2 ]; then
  CURL_PROGRESS=(--progress-bar)
fi
CURL_RETRY=(--retry 3 --retry-delay 2 --connect-timeout 15)

# Pass Authorization via stdin config so GITHUB_TOKEN is never exposed in process args.
curl_with_auth() {
  if [ -n "$TOKEN" ]; then
    printf 'header = "Authorization: Bearer %s"\n' "$TOKEN" | curl --config - "$@"
  else
    curl "$@"
  fi
}

have_python3() {
  command -v python3 >/dev/null 2>&1 && python3 -c 'import json' >/dev/null 2>&1
}

resolve_latest_version() {
  if [ "$HAVE_GH" = true ]; then
    gh release view --repo "$REPO" --json tagName --jq .tagName
    return
  fi
  if [ -n "$TOKEN" ] && have_python3; then
    local body tag
    if body="$(curl_with_auth -fsSL -H "Accept: application/vnd.github+json" "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null)"; then
      tag="$(printf '%s' "$body" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("tag_name",""))' 2>/dev/null || true)"
      if [ -n "$tag" ]; then
        echo "$tag"
        return
      fi
    fi
  fi
  local location
  location="$(curl -sSI --max-time 20 "${CURL_RETRY[@]}" "https://github.com/${REPO}/releases/latest" | tr -d '\r' | awk 'tolower($1) == "location:" { print $2 }' | tail -n 1 || true)"
  if [ -z "$location" ]; then
    echo "Failed to resolve latest release for ${REPO}. Set GITHUB_TOKEN (or install gh: brew install gh && gh auth login)." >&2
    return 1
  fi
  echo "${location##*/}"
}

fetch_asset() {
  local version="$1" name="$2" dest="$3"
  if [ "$HAVE_GH" = true ]; then
    gh release download "$version" --repo "$REPO" --pattern "$name" --dir "$dest" --clobber
    return
  fi
  if [ -n "$TOKEN" ]; then
    if ! have_python3; then
      echo "python3 is required for GITHUB_TOKEN API downloads. Install gh (brew install gh && gh auth login) or Xcode Command Line Tools." >&2
      return 1
    fi
    local body asset_url
    if body="$(curl_with_auth -fsSL -H "Accept: application/vnd.github+json" "https://api.github.com/repos/${REPO}/releases/tags/${version}" 2>/dev/null)"; then
      asset_url="$(printf '%s' "$body" | python3 -c 'import json,sys; target=sys.argv[1]; assets=json.load(sys.stdin).get("assets",[]); print(next((a["url"] for a in assets if a.get("name")==target), ""))' "$name" 2>/dev/null || true)"
      if [ -n "$asset_url" ] && curl_with_auth -fL "${CURL_RETRY[@]}" "${CURL_PROGRESS[@]}" -H "Accept: application/octet-stream" -o "${dest}/${name}" "$asset_url"; then
        return
      fi
    fi
    echo "Failed to download ${name} (${version}) via GitHub API. Check GITHUB_TOKEN permissions or install gh (brew install gh && gh auth login)." >&2
    return 1
  fi
  if ! curl -fL "${CURL_RETRY[@]}" "${CURL_PROGRESS[@]}" -o "${dest}/${name}" "https://github.com/${REPO}/releases/download/${version}/${name}"; then
    echo "Failed to download ${name} (${version}) from ${REPO}." >&2
    echo "  - The release may still be publishing; retry in a few minutes." >&2
    echo "  - Private repository? Set GITHUB_TOKEN or install gh (brew install gh && gh auth login)." >&2
    return 1
  fi
}

TMP_DIR=""
CLEAN_TMP=0
MOUNT_DIR=""
STAGE_DIR=""
cleanup() {
  if [ -n "$MOUNT_DIR" ]; then
    hdiutil detach "$MOUNT_DIR" -quiet >/dev/null 2>&1 || true
    rm -rf "$MOUNT_DIR"
  fi
  if [ -n "$STAGE_DIR" ]; then
    rm -rf "$STAGE_DIR"
  fi
  if [ "$CLEAN_TMP" = "1" ] && [ -n "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

if [ -n "$ASSET_DIR" ]; then
  TMP_DIR="$ASSET_DIR"
else
  if [ "$VERSION" = "latest" ]; then
    VERSION="$(resolve_latest_version)"
  fi
  echo "Downloading ${VERSION} (${ARCH}) from ${REPO}..."
  TMP_DIR="$(mktemp -d)"
  CLEAN_TMP=1
  fetch_asset "$VERSION" "Vanta_${VERSION#v}_${ASSET_ARCH}.dmg" "$TMP_DIR"
  fetch_asset "$VERSION" "SHA256SUMS" "$TMP_DIR"
fi

DMG="$(find "$TMP_DIR" -maxdepth 1 -type f -name "*_${ASSET_ARCH}.dmg" | head -n 1)"
if [ -z "$DMG" ]; then
  DMG="$(find "$TMP_DIR" -maxdepth 1 -type f -name '*.dmg' | head -n 1)"
fi
if [ -z "$DMG" ]; then
  echo "No matching .dmg found in ${TMP_DIR}" >&2
  exit 1
fi

if [ ! -f "${TMP_DIR}/SHA256SUMS" ]; then
  echo "SHA256SUMS not found in ${TMP_DIR}; refusing to install an unverified disk image." >&2
  echo "  - The release may still be publishing; retry in a few minutes." >&2
  exit 1
fi
DMG_BASE="$(basename "$DMG")"
echo "Verifying ${DMG_BASE}..."
if ! (cd "$TMP_DIR" && awk -v f="$DMG_BASE" '{ name=$2; sub(/^\.\//, "", name); if (name == f) print $1 "  " name }' SHA256SUMS > .vanta-sums && [ -s .vanta-sums ] && shasum -a 256 -c .vanta-sums >/dev/null); then
  echo "Checksum verification failed for ${DMG_BASE}" >&2
  exit 1
fi
rm -f "${TMP_DIR}/.vanta-sums"

mkdir -p "$INSTALL_DIR"
if [ ! -w "$INSTALL_DIR" ]; then
  echo "Cannot write to ${INSTALL_DIR}." >&2
  echo "Retry with a writable directory, e.g. INSTALL_DIR=\"${HOME}/Applications\" $0 ${1:-}" >&2
  exit 1
fi

# Ask the installed copy to quit gracefully so it can restore the system proxy
# and stop its managed Mihomo process before the bundle is replaced.
#
# Graceful teardown is not instant: it hands the system proxy back through
# `networksetup`, closes Mihomo's connections, sends SIGTERM to the core and
# waits for it, then stops the privileged service and flushes the DNS cache.
# Budget up to 30s so a slow-but-healthy shutdown is not mistaken for a hang.
QUIT_GRACE_SECONDS=30

# Only match processes whose executable lives inside the installed bundle, so a
# shell command line that merely mentions the path cannot be mistaken for the app.
# Escape regex metacharacters so the bundle path is matched literally (e.g. the
# dot in `Vanta.app`) instead of as a pattern.
regex_escape() {
  printf '%s' "$1" | sed 's/[][\.^$*+?(){}|]/\\&/g'
}
APP_MATCH_PATTERN="^$(regex_escape "${INSTALLED_APP}")/Contents/MacOS/"

is_running() {
  pgrep -f "${APP_MATCH_PATTERN}" >/dev/null 2>&1
}

running_pids() {
  local pid
  for pid in $(pgrep -f "${APP_MATCH_PATTERN}" 2>/dev/null || true); do
    ps -p "${pid}" -o pid=,command= 2>/dev/null || true
  done
}

# Read the bundle id from the installed app instead of assuming it: an older or
# locally built copy can carry a different id, and `tell application id` would
# then fail with -1728 and never reach the running process.
bundle_id_of() {
  local plist="$1/Contents/Info.plist"
  [ -f "$plist" ] || return 0
  /usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist" 2>/dev/null || true
}

if is_running; then
  echo "Quitting running ${INSTALLED_APP}..."
  BUNDLE_ID="$(bundle_id_of "$INSTALLED_APP")"
  BUNDLE_ID="${BUNDLE_ID:-io.github.solarisbytes.vanta}"
  QUIT_REQUESTED=1
  if ! QUIT_ERR="$(osascript -e "tell application id \"${BUNDLE_ID}\" to quit" 2>&1)"; then
    # The quit event never reached the app, so waiting out the grace period
    # would only delay the failure. Report immediately instead.
    QUIT_REQUESTED=0
    echo "Warning: could not send a quit request to ${BUNDLE_ID}: ${QUIT_ERR}" >&2
    echo "  - macOS may be blocking Automation access for this terminal (System Settings > Privacy & Security > Automation)." >&2
  fi
  if [ "$QUIT_REQUESTED" = "1" ]; then
    QUIT_DEADLINE=$(( $(date +%s) + QUIT_GRACE_SECONDS ))
    WAITED=0
    while is_running && [ "$(date +%s)" -lt "$QUIT_DEADLINE" ]; do
      sleep 0.5
      WAITED=$(( WAITED + 1 ))
      # Past the first 5s the app is usually mid-teardown; say so instead of
      # looking hung.
      if [ "$WAITED" -eq 10 ]; then
        echo "  still shutting down (restoring the system proxy and stopping the core)..."
      fi
    done
  fi
  if is_running; then
    if [ "$QUIT_REQUESTED" = "1" ]; then
      echo "${INSTALLED_APP} is still running after ${QUIT_GRACE_SECONDS}s:" >&2
    else
      echo "${INSTALLED_APP} is still running:" >&2
    fi
    running_pids | sed 's/^/  /' >&2
    echo "Quit Vanta from the menu bar and retry, or force it with:" >&2
    echo "  osascript -e 'tell application id \"${BUNDLE_ID}\" to quit'" >&2
    echo "  pkill -f '^${INSTALLED_APP}/Contents/MacOS/'   # skips proxy/core cleanup" >&2
    exit 1
  fi
fi

MOUNT_DIR="$(mktemp -d)"
STAGE_DIR="$(mktemp -d "${INSTALL_DIR}/.vanta-install.XXXXXX")"

echo "Mounting $(basename "$DMG")..."
hdiutil attach "$DMG" -nobrowse -readonly -mountpoint "$MOUNT_DIR" >/dev/null

SOURCE_APP="$(find "$MOUNT_DIR" -maxdepth 2 -type d -name 'Vanta.app' | head -n 1)"
if [ -z "$SOURCE_APP" ]; then
  echo "Vanta.app not found inside $(basename "$DMG")" >&2
  exit 1
fi

# ditto preserves permissions, code signatures and extended attributes.
STAGED_APP="${STAGE_DIR}/Vanta.app"
ditto "$SOURCE_APP" "$STAGED_APP"
hdiutil detach "$MOUNT_DIR" -quiet >/dev/null 2>&1 || true

# Verify the staged bundle's code signature before touching the installed app. Releases are
# ad-hoc signed (linker-signed, no Developer ID), for which `codesign --verify` reports
# "code has no resources but signature indicates they must be present"; only enforce strict
# verification when the bundle actually carries a Developer ID signature. Integrity of
# unsigned/ad-hoc builds is covered by the SHA256SUMS check above.
SIGNATURE_INFO="$(codesign -dv --verbose=4 "$STAGED_APP" 2>&1 || true)"
if printf '%s\n' "$SIGNATURE_INFO" | grep -q '^Authority='; then
  if ! codesign --verify --deep --strict "$STAGED_APP" >/dev/null 2>&1; then
    echo "Code signature verification failed for the downloaded bundle." >&2
    exit 1
  fi
else
  echo "Warning: the downloaded bundle is not Developer ID signed (ad-hoc or unsigned); relying on the SHA256SUMS check." >&2
fi

if [ -d "$INSTALLED_APP" ]; then
  mv "$INSTALLED_APP" "${STAGE_DIR}/Vanta.app.old"
fi
if ! mv "$STAGED_APP" "$INSTALLED_APP"; then
  if [ -d "${STAGE_DIR}/Vanta.app.old" ]; then
    mv "${STAGE_DIR}/Vanta.app.old" "$INSTALLED_APP"
  fi
  echo "Failed to install ${INSTALLED_APP}; previous version restored." >&2
  exit 1
fi

# Never strip Gatekeeper's quarantine flag automatically. Only do it when the user
# explicitly opts in (e.g. for unsigned local builds).
if [ "${VANTA_ALLOW_QUARANTINE_STRIP:-0}" = "1" ]; then
  echo "Warning: clearing com.apple.quarantine on ${INSTALLED_APP} (VANTA_ALLOW_QUARANTINE_STRIP=1)." >&2
  xattr -dr com.apple.quarantine "$INSTALLED_APP" >/dev/null 2>&1 || true
fi

echo "Installed ${INSTALLED_APP}"
if [ "$OPEN_AFTER_INSTALL" = "1" ]; then
  open "$INSTALLED_APP"
fi
