# Vanta

English | [简体中文](README.zh-CN.md)

Vanta — a modern Mihomo desktop client

## Project Scope & Compliance Notice

Vanta is an open-source desktop GUI client for Mihomo (Clash.Meta). It only provides general-purpose network debugging capabilities such as configuration management, policy orchestration, traffic statistics, and local core control.

- **No proxy service**: This project does not bundle nodes, subscription sources, or provider recommendations, and does not operate or sell any network access service.
- **Bring your own configuration**: All subscriptions and configuration files are imported by users themselves; their source and usage are the user's own responsibility.
- **Lawful use**: Please confirm the laws and regulations of your country or region before use. Users are responsible for ensuring their configuration and network behavior are lawful, and must not use this project for any illegal purpose.
- **Open-source distribution**: This project is released on GitHub and does not provide any regional distribution channels or commercial services.

## Disclaimer

This project is provided "as is", without warranty of any kind, express or implied. The authors and contributors are not liable for any direct or indirect damages arising from the use or inability to use this project, nor for configuration content imported by users or their network behavior. See [LICENSE](LICENSE) for details.

## Local Build & Install

```bash
pnpm install
pnpm install:local
```

This builds the release bundle, installs `Vanta.app` into `/Applications`, and launches it. Use `INSTALL_DIR="$HOME/Applications" pnpm install:local` to choose another install directory, or set `OPEN_AFTER_INSTALL=0` to skip launching.

Building requires the updater private key (`bundle.createUpdaterArtifacts` is enabled). Local builds automatically read `.tauri/vanta-updater.key` and `.tauri/vanta-updater.password` (environment variables take precedence when set); both files are ignored by `.gitignore` and never committed. If missing, generate a key with `pnpm tauri signer generate -w .tauri/vanta-updater.key` and sync the public key into `src-tauri/tauri.conf.json`, or export `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` manually.

Release packages bundle the current platform's Mihomo core sidecar (downloaded into `src-tauri/binaries/` by `pnpm fetch:mihomo` before building and never committed), so the app can start without downloading the core. Core auto-updates still download into the app data `bin/` directory and never write back into the signed app bundle. Geo databases (`geoip.metadb` / `geosite.dat`, plus `ASN.mmdb` on demand when a subscription uses `IP-ASN` / `SRC-IP-ASN` rules) are not bundled; they are downloaded on demand through the local proxy only after the core is connected (when missing, the core is bootstrapped with a temporary config and hot-reloaded with the full Geo rules once the download completes).

## Backup Channels

Backup channels support Google Drive, WebDAV, S3-compatible storage, and a local folder.

Google Drive uses OAuth 2.0 PKCE + local loopback redirect, requesting `openid`, `email`, and `drive.file` scopes (no broad Drive access). A built-in desktop OAuth client is used by default: inject it at build time with `VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET`, or provide your own Google Cloud desktop app OAuth client in the channel form under "Advanced options". Refresh tokens are stored in the OS keychain as the channel secret (falling back to a 0600 file when the keychain is unavailable).

Note: Google treats the OAuth Client Secret of a Desktop app as non-confidential, so embedding it in the bundle is expected; do not use Web application credentials. For public distribution, Google requires OAuth app verification for the `drive.file` scope (privacy policy, authorized domains, etc.); before verification, use your own client within the test-user scope.

## GitHub Release

Pushing a `v*` tag (e.g. `git tag v0.1.0 && git push origin v0.1.0`) triggers `.github/workflows/release.yml`, which builds and publishes to the same GitHub Release on macOS (Apple Silicon / Intel), Linux x64, and Windows x64:

- macOS: `.dmg`
- Linux: `.deb`, `.rpm`, `.AppImage`
- Windows: `.msi`, NSIS `.exe`

You can also run the `Release` workflow manually from the Actions page with an existing tag.

### One-click Install (macOS)

Copy and run this to install the latest Release (public repository, no `gh` CLI or token needed):

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash
```

Pin a version or choose an install directory:

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash -s v0.3.1
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | INSTALL_DIR="$HOME/Applications" bash
```

The command downloads and runs `scripts/install-release.sh` from the `main` branch; review it first if you prefer. For private forks, or when you are already logged in with `gh`, fetch the script through the authenticated GitHub API instead:

```bash
gh auth login   # first time only
gh api -H "Accept: application/vnd.github.raw" \
  repos/solarisbytes/vanta/contents/scripts/install-release.sh | bash -s
```

Or run it from inside the repository:

```bash
pnpm install:release          # install the latest Release
pnpm install:release v0.3.1   # install a specific version

# Without gh, fall back to curl + GitHub token (token needed for private repos)
GITHUB_TOKEN=ghp_xxx pnpm install:release
```

The script prefers a logged-in `gh` CLI and falls back to `curl` (no token needed for public repositories). It downloads the `.dmg` for the current architecture, verifies `SHA256SUMS`, gracefully quits a running Vanta, replaces `/Applications/Vanta.app`, and launches it. Gatekeeper's quarantine attribute is kept by default (set `VANTA_ALLOW_QUARANTINE_STRIP=1` to strip it explicitly for unsigned builds). Use `INSTALL_DIR` to choose an install directory, or `OPEN_AFTER_INSTALL=0` to skip launching.

If you prefer not to download from GitHub, installing from local source requires no GitHub credentials:

```bash
pnpm install:local
```

### Opening Unsigned Builds

Current release packages are not code-signed (no Apple / Windows developer certificate):

- **macOS**: Apps downloaded from GitHub Release are blocked by Gatekeeper on first launch. Go to "System Settings → Privacy & Security" and click "Open Anyway", or right-click the app and choose "Open"; alternatively run:

  ```bash
  xattr -dr com.apple.quarantine /Applications/Vanta.app
  ```

  Local builds installed via `pnpm install:local` carry no network quarantine attribute and are unaffected.

- **Windows**: When SmartScreen warns about an "unknown publisher", click "More info → Run anyway".
- Every Release ships with `SHA256SUMS` so you can verify download integrity:

  ```bash
  sha256sum -c SHA256SUMS
  ```

### Core Manifest Signing (Independent of OS Certificates)

The Release workflow generates `core-manifest.json` (listing Mihomo core assets and SHA-256 for each platform), signs it with the updater minisign private key, and uploads `core-manifest.json` and `core-manifest.json.sig`. In-app core updates verify the manifest signature (public key matches `plugins.updater.pubkey`) and the downloaded asset's SHA-256, refusing installation on failure. First-launch on-demand core downloads use the same verification flow.

> Note: Older Releases without `core-manifest.json` will fail core auto/manual updates with a missing signed manifest error; make sure this file and its `.sig` are uploaded when publishing a new version.

## App Updates

The in-app update entry is under **Settings → Software update**. The app checks `latest.json` from GitHub Release at the configured interval; when a new version is found it can download, verify the signature, install, and restart the app to finish.

Configure these repository Secrets before releasing:

- `TAURI_SIGNING_PRIVATE_KEY`: Tauri updater private key content (or path to a local key file)
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: private key password

The public key lives in `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`. To regenerate the key pair:

```bash
pnpm tauri signer generate -w .tauri/vanta-updater.key
```

Replace `pubkey` with the generated `.pub` content, and configure the private key content (not a file path) and password in GitHub Secrets (`core-manifest.json` is signed with the same key, so `tauri signer sign` must be able to read the private key content). The Release workflow builds updater artifacts for each platform, generates signatures, and uploads the merged `latest.json`.

## Tray Interaction

- **macOS**: when the main window is visible or minimized, an unmodified left-click on the menu bar icon focuses the main window; when the window is hidden to the tray (closed window or silent start), left-click opens the tray menu (which includes "Open Main Window"). Control-click and right-click always open the tray menu, while Shift/Option/Command-modified clicks pass through to AppKit/system handling (e.g. Command-drag reorders menu bar items).
- **Windows**: left-clicking the tray icon always shows/focuses the main window; right-click opens the tray menu (which includes "Open Main Window").
- **Linux**: AppIndicator cannot distinguish left and right clicks, so clicking the tray always opens the menu (which includes "Open Main Window").

## Resource Usage Optimizations

- The core log level can be adjusted under **Settings → Logs**, defaulting to `warning` (warnings and errors only) to avoid logging every connection.
- For `url-test` / `fallback` / `load-balance` groups from subscriptions, the runtime config clamps the probe interval to a minimum of 600 seconds (user-defined groups keep the configured interval).
- When the window is hidden/minimized to the tray, connection snapshots drop to every 5 seconds and UI events for traffic/memory are skipped (tray speed and statistics keep recording); scheduled delay tests pause while the window is invisible.

## Leak Protection

**Settings → DNS & leak protection → Leak protection** enables one-click TUN full tunnel, DNS takeover, encrypted DNS upstreams, and QUIC / DoT / common DoH blocking rules, and shows the core-level protection status in settings; an optional strict mode additionally blocks common WebRTC STUN/TURN ports. Browser Secure DNS and WebRTC still need to be disabled in the browser as needed and verified with the "Leak self-test".

## Contributing & Security Disclosure

- Please read [CONTRIBUTING.md](CONTRIBUTING.md) before contributing.
- Report security issues privately as described in [SECURITY.md](SECURITY.md); do not disclose details in public issues.

## License

This project is open-sourced under the [MIT License](LICENSE).
