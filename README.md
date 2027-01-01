# Vanta

English | [简体中文](README.zh-CN.md)

Vanta — a modern Mihomo (Clash.Meta) desktop client for macOS, Linux and Windows.

## Features

- Profile & subscription management, policy orchestration, rule testing, traffic statistics
- System proxy, TUN mode, DNS takeover, leak protection
- Backups to Google Drive, WebDAV, S3-compatible storage, or a local folder
- Core & app auto-update (signed), bundled Mihomo sidecar, Geo data downloaded on demand

## Install (macOS)

Install the latest GitHub Release with one command:

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash
```

Pin a version (replace `vX.Y.Z` with any tag from [Releases](https://github.com/solarisbytes/vanta/releases)) or choose an install directory:

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash -s vX.Y.Z
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | INSTALL_DIR="$HOME/Applications" bash
```

Build and install from a local checkout (`pnpm install:release` also installs a Release; set `GITHUB_TOKEN` for private repos):

```bash
pnpm install
pnpm install:local
```

Release packages are unsigned. On Windows choose **More info → Run anyway** at the SmartScreen prompt. Every Release ships `SHA256SUMS` for verification.

Privileged TUN service installation is fail-closed: the helper/core sources must be root-owned in a root-locked path, or (on macOS) the app and helper must carry a Developer ID signature matching the compile-time `VANTA_APPLE_TEAM_ID` build setting, or the helper must be the regular non-symlink, non-group/world-writable sibling shipped inside the running Vanta app bundle. Unsigned debug builds require explicitly setting `VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE=1` when enabling the service. Official release bundles are unsigned, but a normal `/Applications` install can still use the macOS privileged TUN service: the running app bundle's own helper is trusted and the privileged copy is still SHA-256 verified. The bundled Mihomo hash is pinned at compile time; privileged installation never accepts a replaced binary from a user-writable directory.

### macOS unsigned app note

If macOS refuses to open the app with a message like **"Vanta is damaged and can't be opened"** or **"cannot be opened because the developer cannot be verified"**, clear the quarantine flag:

```bash
xattr -dr com.apple.quarantine /Applications/Vanta.app
```

Alternatively open **System Settings → Privacy & Security** and click **Open Anyway**. If you installed to a custom directory, adjust the path accordingly.

## Build & Release

- `pnpm tauri:dev` / `pnpm tauri:build` — dev run / release bundle; `pnpm fetch:mihomo` prepares the Mihomo sidecar in `src-tauri/binaries/`.
- Dev runs and locally built bundles report a `-dev` version suffix (e.g. `v0.7.0-dev`); official release builds stay plain semver. Set `VANTA_VERSION_SUFFIX=` to build an unsuffixed local release.
- Builds need the updater signing key: `.tauri/vanta-updater.key` and `.tauri/vanta-updater.password`, or `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The public key lives in `src-tauri/tauri.conf.json`.
- Pushing a `v*` tag runs `.github/workflows/release.yml` and publishes macOS `.dmg` (arm64/x64), Linux `.deb`/`.rpm`/`.AppImage`, Windows `.msi`/NSIS `.exe`, plus `latest.json`, `core-manifest.json` (+ `.sig`) and `SHA256SUMS`.

## Notes

- In-app updates live under **Settings → Software update** and verify the signed `latest.json`; core updates verify the signed `core-manifest.json`.
- Geo databases (`geoip.metadb`, `geosite.dat`, optional `ASN.mmdb`) are not bundled; they download through the local proxy after the core connects.
- Google Drive backups use OAuth 2.0 PKCE with a built-in desktop client (injected at build time via `VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET`, wired to repository secrets in the release workflow, or your own client in the channel's advanced options); secrets are stored in the OS keychain.

## Scope & Compliance

Vanta is an open-source GUI for Mihomo (Clash.Meta). It is not affiliated with, endorsed by, or sponsored by MetaCubeX, the Mihomo/Clash projects, Google, or any proxy or cloud storage provider.

Vanta provides no proxy service, nodes, subscriptions, or recommendations — you bring your own configuration and are solely responsible for:

- ensuring your use complies with the laws and regulations that apply to you;
- the legality and trustworthiness of profiles, subscriptions, nodes and backup destinations you import or configure;
- any changes Vanta makes to your system proxy, DNS, TUN/routing settings or privileged service (including network disruption or leaks caused by misconfiguration);
- the security of credentials stored in the OS keychain and of your backed-up data;
- complying with the terms of service of third-party services you connect (Google Drive, WebDAV, S3-compatible storage) and upstream sources (Mihomo releases, Geo databases).

Release packages are unsigned, and auto-updated core binaries and Geo databases come from upstream sources; you accept the associated risk when you install the app or enable updates. Vanta is provided "as is", without warranty of any kind, express or implied, and the authors are not liable for any damages or losses arising from its use; see [LICENSE](LICENSE). If you do not agree, do not use the software.

## Contributing & Security

Read [CONTRIBUTING.md](CONTRIBUTING.md) before contributing; [AGENTS.md](AGENTS.md) covers commands, fatal red lines, and the acceptance gate. Report security issues privately per [SECURITY.md](SECURITY.md), and see [PRIVACY.md](PRIVACY.md) for how Vanta handles your data.
