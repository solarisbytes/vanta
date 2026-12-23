# Privacy Policy

Vanta is a local desktop client for the Mihomo proxy core. This policy explains what
data Vanta handles, which network requests it can make, what system access it uses,
and how long local data is kept.

## Data we collect

Vanta does **not** operate any backend service, does **not** include telemetry,
analytics, or crash-reporting SDKs, and does **not** send analytics or crash reports
anywhere. There is no Vanta account and no usage data is attached to any request.
All configuration, profiles, overrides, credentials, backups, and logs stay on your
device unless you explicitly configure a remote backup, remote profile, or remote
rule-pack source.

## Network requests

Requests marked **direct** use your operating system network connection. Requests
marked **local proxy** are sent through Vanta's local Mihomo mixed port
(`127.0.0.1:<mixed_port>`). Update checks (core, desktop app, GeoData), scheduled
remote profile/rule-pack refreshes (when such sources are configured), and
startup/enter/periodic delay tests are enabled by default and can be disabled in
Settings (toggle off or set the interval to 0). Scheduled backups run only when you
configure them. Leak checks and network diagnostics run only when you trigger them.
The Mihomo core itself connects to the proxy nodes, DNS servers, and rule providers
configured in your active profile.

| Host or endpoint                                                                                     | Purpose                                                                                                                                                                                                                                                                                                                                | Trigger                                                                                   | Route                                                                                                                                      |
| ---------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `github.com`                                                                                         | Core update manifest/signature/archive (`github.com/solarisbytes/vanta/releases/latest/download/core-manifest.json`), desktop app update manifest and signed assets (`github.com/solarisbytes/vanta/releases/latest/download/latest.json`), and Geo database releases (`github.com/MetaCubeX/meta-rules-dat/releases/download/latest`) | Manual or automatic update checks; Geo database bootstrap/refresh after the core connects | Core and app updates direct; Geo database downloads through the local proxy                                                                |
| `www.gstatic.com` (`generate_204`)                                                                   | Default delay-test / connectivity probe URL (configurable in settings or profile)                                                                                                                                                                                                                                                      | Delay tests and node health checks                                                        | Through the local Mihomo core/proxy                                                                                                        |
| `api.ipify.org`, `ifconfig.me`                                                                       | Egress IP diagnostics: primary and fallback echo endpoints                                                                                                                                                                                                                                                                             | User-triggered diagnostics only                                                           | Local proxy (`127.0.0.1:<mixed_port>`); `api.ipify.org` also appears in a toolbox curl command that Vanta only displays and never executes |
| `ipinfo.io`, `ipv4.icanhazip.com`, `ipv6.icanhazip.com`, `ipleak.net`                                | Leak self-check: IPv4/IPv6 egress echo, DNS resolver probe, and IP metadata enrichment                                                                                                                                                                                                                                                 | User-triggered leak check only                                                            | Direct                                                                                                                                     |
| `accounts.google.com`, `oauth2.googleapis.com`, `openidconnect.googleapis.com`, `www.googleapis.com` | Optional Google Drive backup OAuth and Drive API (`drive.file` scope)                                                                                                                                                                                                                                                                  | Only when Google Drive backup is enabled and you connect, back up, or restore             | Direct                                                                                                                                     |
| `s3.<region>.amazonaws.com` and user-configured WebDAV / S3-compatible endpoint URLs                 | Optional remote backups to the endpoint you configure                                                                                                                                                                                                                                                                                  | User-configured, manual, or scheduled backups                                             | Direct to the configured endpoint                                                                                                          |
| Remote profile URLs (user-configured)                                                                | Download/refresh subscription profiles                                                                                                                                                                                                                                                                                                 | Profile add/refresh or scheduled refresh                                                  | Your chosen fetch mode: direct, local proxy, or automatic fallback                                                                         |
| Remote rule-pack URLs (user-configured)                                                              | Fetch remote rule-pack manifests and snapshots                                                                                                                                                                                                                                                                                         | Rule-pack add/update/refresh                                                              | Direct HTTPS with public-IP-only DNS validation and same-origin redirects                                                                  |
| Plain DNS `223.5.5.5`, `119.29.29.29`                                                                | Injected as `proxy-server-nameserver`, `default-nameserver`, and `direct-nameserver` under TUN DNS hardening (`leak_safe`, `custom`, and leak-protection policies) for proxy-server bootstrap and direct traffic resolution                                                                                                            | While TUN DNS hardening is active and the core resolves those queries                     | Through the Mihomo core as plain DNS (port 53); `direct-nameserver` is queried only after a DIRECT rule                                    |
| DNS DoH presets `1.1.1.1`, `8.8.8.8`, `223.5.5.5`, `1.12.12.12` (`https://<ip>/dns-query`)           | Default DNS-over-HTTPS resolvers used when selected in DNS settings or the active profile; under TUN DNS hardening `1.1.1.1`/`8.8.8.8` are the leak-safe upstreams and `223.5.5.5`/`1.12.12.12` are the `geosite:cn` split-DNS upstreams. `223.5.5.5` is used both as plain DNS above and as a DoH preset here                         | While the core resolves DNS with those settings                                           | Through the Mihomo core according to your DNS and routing configuration; split-DNS DoH upstreams are routed DIRECT                         |
| User-entered diagnostic target (domain, IP, or HTTP(S) URL)                                          | DNS/rule/route resolution and delay probe: DNS query through the core, local rule match, and `/proxies/:name/delay?url=<target>` latency probe                                                                                                                                                                                         | Diagnostics drawer action only                                                            | Mihomo core DNS via the local controller; delay probe `/proxies/:name/delay?url=` through the local controller and selected node           |
| `127.0.0.1` (local controller and mixed port)                                                        | Local IPC between Vanta and Mihomo: controller API, connection snapshots, diagnostics/GeoData bootstrap proxy                                                                                                                                                                                                                          | While the core is running                                                                 | Loopback only; controller is bound to loopback with a generated bearer secret                                                              |

## Google Drive backup (optional)

If you enable the optional Google Drive backup channel:

- Vanta requests the `https://www.googleapis.com/auth/drive.file` scope, which only
  allows access to files and folders that **Vanta itself creates** in your Google
  Drive.
- The OAuth refresh token and any custom OAuth client secret you provide are stored
  locally in your operating system keychain (or the local app data directory when no
  keychain is available). They are never sent anywhere except Google's OAuth token
  endpoint.
- Backup snapshots (your Vanta profiles, global overrides, profile composition,
  and remote rule-pack configuration) are uploaded directly from your device to
  your own Google Drive folder using the Google Drive REST API. They do not pass
  through any Vanta-operated server.
- Vanta does not read, list or transmit any other files in your Google Drive.

You can revoke Vanta's access at any time from your Google Account permissions page
(https://myaccount.google.com/permissions). Remove the stored token by
disconnecting the channel (which deletes its OS keychain entry) or deleting it in
your OS credential manager; deleting the app data directory alone does not remove
OS keychain entries.

## Other backup channels

WebDAV, S3-compatible storage and local folder backups connect directly from your
device to the endpoint you configure. Channel secrets (WebDAV/S3/OAuth credentials)
are stored in your operating system keychain and are only sent to that endpoint. When
the OS keychain is unavailable, Vanta falls back to storing those channel secrets in
the local app data directory. Optional end-to-end backup encryption uses
XChaCha20-Poly1305 with an Argon2id-derived key from a passphrase stored only in the
OS keychain; saving the passphrase fails when the OS keychain is unavailable, with no
local plaintext fallback.

## Permissions and system access

- **Tauri capabilities** (`src-tauri/capabilities/default.json`): event listen/unlisten,
  OS locale/platform query, dialog open, and main-window controls (start dragging,
  is-visible, is-minimized, minimize, toggle maximize, close, hide, show, set focus).
  No shell, filesystem-wide, HTTP, or arbitrary process permissions are granted to the
  webview.
- **Content Security Policy**: the production webview CSP restricts `connect-src` to
  `'self' ipc: http://ipc.localhost`, so the webview cannot call external hosts.
  Development builds add only the local Vite origins `http://localhost:1420` and
  `ws://localhost:1421`. Frontend production code contains no direct `fetch`,
  `XMLHttpRequest`, `WebSocket`, `EventSource`, or `sendBeacon` calls; IPC goes through
  Tauri commands.
- **System proxy**: when you enable the system proxy setting, Vanta sets the OS proxy
  to its local mixed port and restores the previous proxy settings on disable or app
  exit.
- **TUN helper**: optional TUN mode installs a privileged helper on macOS
  (`/Library/Application Support/Vanta`) or Linux (`/var/lib/vanta`). It runs a
  root-owned copy of the Mihomo binary, enforces root-owned non-writable binaries and
  policy files, and exposes a mode-0600 Unix socket that verifies the peer UID before
  accepting requests. Installing or updating the helper triggers an admin prompt.
- **Launch at login**: optional, implemented on macOS via a user LaunchAgent plist in
  `~/Library/LaunchAgents`.
- **Global shortcuts**: optional system-wide shortcuts registered through the Tauri
  global-shortcut plugin.
- **Notifications**: native notifications through the Tauri notification plugin.
- **Keychain**: backup channel secrets (WebDAV/S3/OAuth credentials) are stored in the
  OS keychain, with a local app-data fallback only when the keychain is unavailable.
  The optional backup-encryption passphrase is stored only in the OS keychain and has
  no local plaintext fallback.
- **Deep link**: handles `clash://` links passed to the app for profile import.
- **File access**: app-process writes are confined to Vanta's app data directory and
  to files or folders you explicitly choose (profile import/export, local backup
  folder, log export, local Geo database import). The privileged TUN helper and
  autostart entries also write the system locations described above. Running-app
  information comes from Mihomo's connection snapshot, not from scanning
  application folders.

## Local data and retention

Vanta stores local state in its app data directory (files include settings, overrides,
profiles and snapshots, UI state, alert/startup/source state, runtime config, backups,
logs, crash log, and databases):

| Data                                                                                                                                 | Retention and cleanup                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `settings.json`, `overrides.json`, `profiles.json`, `profiles/`, `sources.json`, `sources/`, `ui-state.json`, and other config state | Kept until you delete or change them, restore a backup, or remove the app data.                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `traffic.db` (daily totals, 15-minute totals, per-host/egress/rule/process breakdowns)                                               | Automatically pruned to the last **365 days** once per local calendar day; rows older than the cutoff day are deleted. You can also clear all traffic statistics manually.                                                                                                                                                                                                                                                                                                                                     |
| `health.db` (node health samples)                                                                                                    | Samples older than **7 days** are deleted as new samples are recorded.                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `logs/mihomo.log` and rotated `mihomo-YYYYMMDD.log` archives (plus the privileged service log)                                       | Rotated by local calendar day; archives older than the configured retention (default **7 days**, range 1–365) are deleted. Mode 0600. Deliberately no per-file or total size cap within a single day; clear or export logs manually. Messages are redacted for URLs/secrets and truncated to 16 KiB.                                                                                                                                                                                                           |
| `crash.log`                                                                                                                          | Local panic lines only (never uploaded): redacted for URLs/secrets, flattened and truncated to 8 KiB per line, mode 0600, included in log export, and cleared by Clear logs.                                                                                                                                                                                                                                                                                                                                   |
| `geoip.metadb`, `geosite.dat`, `ASN.mmdb`                                                                                            | Downloaded Geo databases cached locally, replaced on update, and removed with app data deletion or reset.                                                                                                                                                                                                                                                                                                                                                                                                      |
| `backup.json`, `backup-local/`, and exported/remote backup snapshots                                                                 | Retained per your configured backup settings or until deleted. Backups intentionally exclude device/volatile state (device preferences, controller secrets, UI state, derived statistics, runtime/cache files). `backup.json` stores backup channel configuration, status metadata, and a passphrase-presence marker; channel secrets live in the OS keychain (or are stored in this mode-0600 file only when the OS keychain is unavailable), and the optional E2EE passphrase lives only in the OS keychain. |

Logs and crash lines are redacted before writing. You control log export, log
clearing, traffic-statistics clearing, and backup deletion from the app or by removing
the app data directory. Vanta does not upload logs, crash logs, or databases.

## Contact

Questions about this policy: open an issue at
https://github.com/solarisbytes/vanta/issues
