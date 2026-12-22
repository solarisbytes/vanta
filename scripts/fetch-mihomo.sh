#!/usr/bin/env bash
set -euo pipefail

# Download Mihomo (Clash.Meta) core binary for the current OS and architecture into
# src-tauri/binaries for both dev runs and release builds (bundled as a Tauri externalBin sidecar).
# Supported: macOS, Linux, and Windows (run via Git Bash/MSYS on Windows).
# Usage: ./scripts/fetch-mihomo.sh [--force] [version]
#
# Env:
#   MIHOMO_ARCHIVE_CACHE_DIR  Directory used to cache the verified release archive
#                             between runs (used by CI). The archive is still
#                             re-verified against scripts/mihomo-checksums.txt.
#   MIHOMO_BASE_URL           Override the download base URL (https only).
#   MIHOMO_SHA256             Fallback pinned checksum for the archive.
#   MIHOMO_TARGET_TRIPLE      Cross-compile target triple (e.g. aarch64-apple-darwin).

FORCE=false
VERSION="v1.19.35"

for arg in "$@"; do
  case "$arg" in
    --force|-f)
      FORCE=true
      ;;
    v*)
      VERSION="$arg"
      ;;
    *)
      echo "Unknown argument: $arg" >&2
      exit 1
      ;;
  esac
done

OS_NAME="$(uname -s)"
ARCH="$(uname -m)"

case "$OS_NAME" in
  Darwin*)
    PLATFORM="darwin"
    ;;
  Linux*)
    PLATFORM="linux"
    ;;
  MINGW*|MSYS*|CYGWIN*)
    PLATFORM="windows"
    ;;
  *)
    echo "Unsupported operating system: $OS_NAME" >&2
    exit 1
    ;;
esac

case "$ARCH" in
  arm64|aarch64|ARM64|AARCH64)
    ARCH="arm64"
    ;;
  x86_64|amd64|AMD64)
    ARCH="x86_64"
    ;;
esac

case "${MIHOMO_TARGET_TRIPLE:-}" in
  "")
    ;;
  *-apple-darwin)
    PLATFORM="darwin"
    ;;
  *-unknown-linux-gnu)
    PLATFORM="linux"
    ;;
  *-pc-windows-msvc)
    PLATFORM="windows"
    ;;
  *)
    echo "Unsupported target triple: ${MIHOMO_TARGET_TRIPLE}" >&2
    exit 1
    ;;
esac
if [ -n "${MIHOMO_TARGET_TRIPLE:-}" ]; then
  case "${MIHOMO_TARGET_TRIPLE%%-*}" in
    aarch64) ARCH="arm64" ;;
    x86_64) ARCH="x86_64" ;;
    *)
      echo "Unsupported target triple: ${MIHOMO_TARGET_TRIPLE}" >&2
      exit 1
      ;;
  esac
fi

case "${PLATFORM}:${ARCH}" in
  darwin:arm64)
    TARGET_TRIPLE="aarch64-apple-darwin"
    ASSET="mihomo-darwin-arm64-${VERSION}.gz"
    ARCHIVE_TYPE="gz"
    ;;
  darwin:x86_64)
    TARGET_TRIPLE="x86_64-apple-darwin"
    ASSET="mihomo-darwin-amd64-${VERSION}.gz"
    ARCHIVE_TYPE="gz"
    ;;
  linux:arm64)
    TARGET_TRIPLE="aarch64-unknown-linux-gnu"
    ASSET="mihomo-linux-arm64-${VERSION}.gz"
    ARCHIVE_TYPE="gz"
    ;;
  linux:x86_64)
    TARGET_TRIPLE="x86_64-unknown-linux-gnu"
    ASSET="mihomo-linux-amd64-${VERSION}.gz"
    ARCHIVE_TYPE="gz"
    ;;
  windows:arm64)
    TARGET_TRIPLE="aarch64-pc-windows-msvc"
    ASSET="mihomo-windows-arm64-${VERSION}.zip"
    ARCHIVE_TYPE="zip"
    ;;
  windows:x86_64)
    TARGET_TRIPLE="x86_64-pc-windows-msvc"
    ASSET="mihomo-windows-amd64-${VERSION}.zip"
    ARCHIVE_TYPE="zip"
    ;;
  *)
    echo "Unsupported platform/architecture: ${PLATFORM}/${ARCH}" >&2
    exit 1
    ;;
esac

BIN_DIR="$(cd "$(dirname "$0")/.." && pwd)/src-tauri/binaries"
mkdir -p "$BIN_DIR"

if [ "$PLATFORM" = "windows" ]; then
  OUT_BIN="${BIN_DIR}/mihomo-${TARGET_TRIPLE}.exe"
else
  OUT_BIN="${BIN_DIR}/mihomo-${TARGET_TRIPLE}"
fi

if [ "$FORCE" = false ] && [ -x "$OUT_BIN" ] && [ -s "$OUT_BIN" ]; then
  echo "Mihomo sidecar already exists: $OUT_BIN (pass --force to re-download)"
  exit 0
fi

BASE_URL="${MIHOMO_BASE_URL:-https://github.com/MetaCubeX/mihomo/releases/download}"
case "$BASE_URL" in
  https://*) ;;
  *)
    echo "MIHOMO_BASE_URL must use https:// (got: $BASE_URL)" >&2
    exit 1
    ;;
esac
URL="${BASE_URL%/}/${VERSION}/${ASSET}"

CHECKSUMS_FILE="$(cd "$(dirname "$0")" && pwd)/mihomo-checksums.txt"
# Prints the lowercase SHA-256 of a file using whichever tool is available.
sha256_file() {
  local hash
  if command -v sha256sum >/dev/null 2>&1; then
    hash="$(sha256sum "$1" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    hash="$(shasum -a 256 "$1" | awk '{print $1}')"
  else
    echo "No sha256 tool (sha256sum/shasum) available" >&2
    return 1
  fi
  printf '%s\n' "$hash" | tr 'A-F' 'a-f'
}
TMP_DIR="$(mktemp -d)"
TMP_BIN="${OUT_BIN}.tmp"
# Optional directory keeping the verified release archive between runs (used by CI).
ARCHIVE_CACHE_DIR="${MIHOMO_ARCHIVE_CACHE_DIR:-}"
cleanup() {
  rm -rf "$TMP_DIR"
  rm -f "$TMP_BIN"
}
trap cleanup EXIT

ARCHIVE_PATH="${TMP_DIR}/${ASSET}"

EXPECTED_SHA=""
if [ -f "$CHECKSUMS_FILE" ]; then
  EXPECTED_SHA="$(awk -v name="$ASSET" '$2 == name { print $1; exit }' "$CHECKSUMS_FILE")"
fi
if [ -z "$EXPECTED_SHA" ] && [ -n "${MIHOMO_SHA256:-}" ]; then
  EXPECTED_SHA="$MIHOMO_SHA256"
fi
if [ -z "$EXPECTED_SHA" ]; then
  echo "No pinned SHA-256 for ${ASSET}. Add it to scripts/mihomo-checksums.txt or set MIHOMO_SHA256." >&2
  exit 1
fi
EXPECTED_SHA="$(printf '%s' "$EXPECTED_SHA" | tr 'A-F' 'a-f')"

# Prefer a cached archive, but only after re-verifying it: a cache hit must never
# bypass the pinned SHA-256 check. A corrupt entry is discarded and re-downloaded.
CACHED_ARCHIVE=""
if [ -n "$ARCHIVE_CACHE_DIR" ] && [ -s "${ARCHIVE_CACHE_DIR}/${ASSET}" ]; then
  CACHED_ARCHIVE="${ARCHIVE_CACHE_DIR}/${ASSET}"
fi

if [ -n "$CACHED_ARCHIVE" ] && cp "$CACHED_ARCHIVE" "$ARCHIVE_PATH" &&
  [ "$(sha256_file "$ARCHIVE_PATH")" = "$EXPECTED_SHA" ]; then
  echo "Using cached archive $CACHED_ARCHIVE"
else
  if [ -n "$CACHED_ARCHIVE" ]; then
    echo "Cached archive $CACHED_ARCHIVE failed SHA-256 verification; re-downloading." >&2
    rm -f "$CACHED_ARCHIVE"
  fi
  echo "Downloading $URL..."
  curl -fL --retry 3 --retry-delay 2 -o "$ARCHIVE_PATH" "$URL"
  ACTUAL_SHA="$(sha256_file "$ARCHIVE_PATH")"
  if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    echo "SHA-256 mismatch for ${ASSET}: expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}" >&2
    exit 1
  fi
  # Only cache archives that passed verification, so a bad download can never poison it.
  if [ -n "$ARCHIVE_CACHE_DIR" ]; then
    mkdir -p "$ARCHIVE_CACHE_DIR"
    cp "$ARCHIVE_PATH" "${ARCHIVE_CACHE_DIR}/${ASSET}.tmp"
    mv -f "${ARCHIVE_CACHE_DIR}/${ASSET}.tmp" "${ARCHIVE_CACHE_DIR}/${ASSET}"
    echo "Cached verified archive at ${ARCHIVE_CACHE_DIR}/${ASSET}"
  fi
fi
echo "Verified SHA-256 for ${ASSET}"

if [ "$ARCHIVE_TYPE" = "gz" ]; then
  gunzip -c "$ARCHIVE_PATH" > "$TMP_BIN"
else
  EXTRACT_DIR="${TMP_DIR}/extract"
  mkdir -p "$EXTRACT_DIR"
  EXTRACTED=false
  if command -v unzip >/dev/null 2>&1; then
    unzip -oq "$ARCHIVE_PATH" -d "$EXTRACT_DIR" && EXTRACTED=true
  fi
  if [ "$EXTRACTED" = false ] && [ "$PLATFORM" = "windows" ]; then
    # Do not use Expand-Archive here: on Windows runners Windows PowerShell 5.1 inherits
    # PowerShell 7's PSModulePath and fails with "Cannot find an overload for
    # ExtractToDirectory". Call the .NET API directly instead, and fall back to Windows'
    # bundled bsdtar (Git Bash's GNU tar cannot read zip archives).
    if command -v powershell.exe >/dev/null 2>&1 && command -v cygpath >/dev/null 2>&1; then
      powershell.exe -NoProfile -NonInteractive -Command \
        "Add-Type -AssemblyName System.IO.Compression.FileSystem; [System.IO.Compression.ZipFile]::ExtractToDirectory('$(cygpath -w "$ARCHIVE_PATH")', '$(cygpath -w "$EXTRACT_DIR")')" \
        && EXTRACTED=true
    fi
    if [ "$EXTRACTED" = false ]; then
      WIN_TAR="${SYSTEMROOT:-C:\\Windows}\\System32\\tar.exe"
      if command -v cygpath >/dev/null 2>&1; then
        WIN_TAR="$(cygpath -u "$WIN_TAR")"
      fi
      if [ -f "$WIN_TAR" ] && "$WIN_TAR" -xf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"; then
        EXTRACTED=true
      fi
    fi
  fi
  if [ "$EXTRACTED" = false ] && [ "$PLATFORM" != "windows" ] && command -v tar >/dev/null 2>&1; then
    tar -xf "$ARCHIVE_PATH" -C "$EXTRACT_DIR" && EXTRACTED=true
  fi
  if [ "$EXTRACTED" = false ]; then
    echo "Need unzip, PowerShell or tar to extract ${ASSET}" >&2
    exit 1
  fi

  EXTRACTED_BIN="$(find "$EXTRACT_DIR" -type f -iname '*.exe' | head -n 1)"
  if [ -z "$EXTRACTED_BIN" ]; then
    echo "No .exe binary found in ${ASSET}" >&2
    exit 1
  fi
  cp "$EXTRACTED_BIN" "$TMP_BIN"
fi

if [ ! -s "$TMP_BIN" ]; then
  echo "Downloaded Mihomo binary is empty" >&2
  exit 1
fi

chmod +x "$TMP_BIN"
mv -f "$TMP_BIN" "$OUT_BIN"
echo "Saved Mihomo sidecar to $OUT_BIN"
