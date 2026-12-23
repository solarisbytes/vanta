# Privacy & Telemetry Audit

- **Date:** 2026-12-23
- **Baseline:** Vanta v0.7.0, current HEAD (`a92da31`)
- **Scope:** desktop frontend (`src/`), Tauri backend (`src-tauri/src/`), app/Tauri configuration, dependency manifests, `PRIVACY.md`, and local data stores/retention.

## Method

1. Dependency scan of `package.json` (dependencies, devDependencies, optionalDependencies,
   peerDependencies) and `src-tauri/Cargo.toml` (all dependency sections) for telemetry,
   analytics, crash-reporting, and session-replay SDKs.
2. Production endpoint scan of `src-tauri/src/**/*.rs`, skipping test files and stripping
   inline `#[cfg(test)] mod ... { ... }` blocks, extracting every `http://`/`https://`
   host and public IPv4 literal, classifying loopback/private/documentation/fake-ip
   ranges and template/documentation-only literals, plus `src-tauri/tauri.conf.json`
   updater endpoints with strict normalized placeholder matching.
3. Frontend network-API scan of `src/**/*.ts` and `src/**/*.tsx` (excluding tests) for
   direct `fetch(`, `XMLHttpRequest`, `WebSocket`, `sendBeacon`, and `EventSource` usage
   (whitespace/word-boundary tolerant).
4. CSP and Tauri capability review of `src-tauri/tauri.conf.json` and
   `src-tauri/capabilities/default.json`, plus OS integration review (system proxy, TUN
   helper, autostart, shortcuts, notifications, keychain, deep link, file access).
5. Local data and retention review of app data files, logs, crash log, SQLite stores,
   backups, and redaction paths.
6. Automated guards added in `src-tauri/src/core/privacy_tests.rs` and
   `src-tauri/src/core/traffic_stats.rs` so the policy, CSP boundary, frontend boundary,
   dependency boundary, and traffic retention do not regress silently.

## Conclusion

- **No telemetry, analytics, or crash-reporting SDKs** exist in either dependency
  manifest. No Vanta-operated backend exists.
- **External requests are background-scheduled defaults or user-triggered, with no
  usage data attached.** Update checks (core, desktop app, GeoData), scheduled remote
  profile/rule-pack refreshes (when sources are configured), and startup/enter/periodic
  delay tests are enabled by default and can be disabled in Settings (toggle off or
  interval 0); scheduled backups run only when configured; leak checks and network
  diagnostics are user-triggered.
- **The production webview cannot contact external hosts**: `connect-src` is limited to
  `'self' ipc: http://ipc.localhost`, and production frontend code contains no direct
  network API calls. Development CSP adds only local Vite origins
  (`http://localhost:1420`, `ws://localhost:1421`).
- **Local data retention is bounded or user-controlled**: traffic statistics now prune
  at 365 days, node health at 7 days, logs by daily rotation and 1–365 day retention,
  crash log is redacted and cleared with logs, and backups exclude device/volatile state.
- **Remaining trade-offs are explicit**: same-day log files have no per-file/total byte
  cap by design (daily rotation + retention + manual clear), and OS-level DNS/proxy
  behavior outside Vanta's control is not observable by the app.

## Findings and resolutions

| #   | Finding                                                                                                                                                                      | Resolution                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| i   | `PRIVACY.md` described data handling but omitted several hardcoded third-party endpoints (GitHub, delay test, diagnostics, leak check, Google OAuth/Drive, S3, DNS presets). | Expanded `PRIVACY.md` with a complete request inventory listing host, purpose, trigger, and direct/local-proxy route, plus permissions and local-data/retention sections. Guarded by `privacy_policy_discloses_all_production_external_hosts`.                                                                                                                                                                                                                                                                                                                                                            |
| ii  | `traffic.db` had no retention bound; only manual clear-all existed.                                                                                                          | Added `TRAFFIC_RETENTION_DAYS = 365` and `prune_traffic_history` in `src-tauri/src/core/traffic_stats.rs` deleting rows older than the cutoff day from `traffic_daily_total`, `traffic_daily_dimension`, and `traffic_quarter_hour_total` (cutoff-day rows retained). Runs in a dedicated `spawn_traffic_pruner` background task (60s ticker, `spawn_blocking`) once per local calendar day, with `DailyPruneState` retry on the next 60s tick after failure and error-text-deduped logging, so the 1s collector loop is never blocked. Covered by new Rust unit tests including the failure/repair path. |
| iii | Log files deliberately have no per-file or total size cap within a single local calendar day.                                                                                | Accepted and documented trade-off: daily rotation caps the number of files, retention deletes old archives (default 7 days, clamp 1–365), and users can clear/export logs manually. Existing test `large_same_day_file_is_not_split_by_size` and settings UI copy document the behavior; no behavior change.                                                                                                                                                                                                                                                                                              |
| iv  | `crash.log` could expose URLs/secrets or grow unbounded per panic.                                                                                                           | Verified existing behavior: panic lines are redacted (`logging::redact_sensitive`), flattened, truncated to 8 KiB per line, written mode 0600, included in log export, and cleared by Clear logs. Documented explicitly in `PRIVACY.md`; no code change required.                                                                                                                                                                                                                                                                                                                                         |
| v   | Policy/CSP/frontend/dependency boundaries were only manually verifiable.                                                                                                     | Added four regression guards plus scanner/helper counterexample tests in `src-tauri/src/core/privacy_tests.rs`: production-host/IP disclosure (Rust + updater config), CSP connect-src restriction, no direct frontend network APIs, and no telemetry/analytics SDK dependencies.                                                                                                                                                                                                                                                                                                                         |

## Network request inventory

| Host / endpoint                                                                                      | Purpose                                                                                                                                                                                                                  | Trigger                                                                       | Route                                                                                                                    |
| ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `github.com`                                                                                         | Core manifest/signature/archive (`solarisbytes/vanta` releases), app updater manifest/assets, GeoData (`MetaCubeX/meta-rules-dat`)                                                                                       | Manual/automatic update checks; GeoData bootstrap/refresh after core connects | Core/app updates direct; GeoData through local mixed-port proxy                                                          |
| `www.gstatic.com` (`https://www.gstatic.com/generate_204`)                                           | Default delay/connectivity probe URL (configurable)                                                                                                                                                                      | Delay tests and node health checks                                            | Through local Mihomo core/proxy                                                                                          |
| `api.ipify.org`, `ifconfig.me`                                                                       | Egress IP diagnostics (primary/fallback)                                                                                                                                                                                 | User-triggered diagnostics only                                               | Local proxy (`127.0.0.1:<mixed_port>`); `api.ipify.org` also appears in a displayed-only curl template                   |
| `ipinfo.io`, `ipv4.icanhazip.com`, `ipv6.icanhazip.com`, `ipleak.net`                                | Leak check: IPv4/IPv6 egress echo, DNS resolver probe, IP metadata                                                                                                                                                       | User-triggered leak check only (`leak_check.rs`)                              | Direct                                                                                                                   |
| `accounts.google.com`, `oauth2.googleapis.com`, `openidconnect.googleapis.com`, `www.googleapis.com` | Optional Google Drive backup OAuth and Drive API (`drive.file` scope)                                                                                                                                                    | Google Drive backup enabled and connected/used                                | Direct                                                                                                                   |
| `s3.<region>.amazonaws.com` and user-configured WebDAV/S3-compatible endpoint URLs                   | Optional remote backups                                                                                                                                                                                                  | User-configured/manual/scheduled backups                                      | Direct to configured endpoint                                                                                            |
| User-configured remote profile URLs                                                                  | Subscription profile download/refresh                                                                                                                                                                                    | User add/refresh or scheduled refresh                                         | Chosen fetch mode: direct, local proxy, or auto                                                                          |
| User-configured remote rule-pack URLs                                                                | Rule-pack manifest/snapshot fetch                                                                                                                                                                                        | Rule-pack add/update/refresh                                                  | Direct HTTPS, public-IP-only DNS validation, same-origin redirects                                                       |
| Plain DNS `223.5.5.5`, `119.29.29.29`                                                                | Injected as `proxy-server-nameserver`, `default-nameserver`, `direct-nameserver` under TUN DNS hardening (`leak_safe`/`custom`/leak protection)                                                                          | While TUN DNS hardening is active and core resolves those queries             | Through Mihomo core as plain DNS (port 53); `direct-nameserver` queried only after a DIRECT rule                         |
| DNS DoH presets `1.1.1.1`, `8.8.8.8`, `223.5.5.5`, `1.12.12.12`                                      | Default DoH resolvers when selected in settings/profile; TUN hardening uses `1.1.1.1`/`8.8.8.8` leak-safe and `223.5.5.5`/`1.12.12.12` for `geosite:cn` split DNS (`223.5.5.5` is both plain DNS above and a DoH preset) | Core DNS resolution                                                           | Through Mihomo core per active DNS/routing config; split-DNS DoH upstreams routed DIRECT                                 |
| User-entered diagnostic target (domain, IP, or HTTP(S) URL)                                          | DNS/rule/route resolution and delay probe: core DNS query, local rule match, `/proxies/:name/delay?url=<target>` latency probe                                                                                           | Diagnostics drawer action only                                                | Mihomo core DNS via local controller; delay probe `/proxies/:name/delay?url=` through local controller and selected node |
| `127.0.0.1` local controller/mixed port                                                              | Local IPC: controller API, connection snapshots, diagnostics/GeoData bootstrap proxy                                                                                                                                     | While core runs                                                               | Loopback only; bearer-authenticated controller bound to `127.0.0.1`                                                      |
| Mihomo core upstreams                                                                                | Proxy nodes, DNS servers, and rule providers from the active profile                                                                                                                                                     | While core runs                                                               | Mihomo core per profile/routing                                                                                          |

`www.apple.com` appears only as a plist XML DTD identifier written into local files and
is never fetched. The scan ignores it along with loopback and documentation placeholders.

## Permissions inventory

- **Capabilities (`src-tauri/capabilities/default.json`):** event listen/unlisten,
  OS locale/platform, dialog open, and main-window drag/visible/minimized/minimize/
  toggle-maximize/close/hide/show/focus. No shell, broad filesystem, or HTTP permissions.
- **CSP (`src-tauri/tauri.conf.json`):** production `connect-src` is `'self' ipc:
http://ipc.localhost`; development `devCsp` adds only `http://localhost:1420` and
  `ws://localhost:1421`. Other directives restrict scripts/styles/images/fonts and set
  `object-src 'none'`, `base-uri 'none'`, `form-action 'none'`, `frame-ancestors 'none'`.
- **System proxy:** set/restore OS proxy only when enabled; restored on exit.
- **Privileged TUN helper:** macOS `/Library/Application Support/Vanta` or Linux
  `/var/lib/vanta`; root-owned binary/policy, mode-0600 Unix socket, peer UID check,
  admin prompt for install/update.
- **Autostart:** optional macOS LaunchAgent in `~/Library/LaunchAgents`.
- **Global shortcuts / notifications:** optional Tauri plugins.
- **Keychain:** optional backup channel secrets (WebDAV/S3/OAuth) in OS keychain, with
  local app-data fallback only when the keyring is unavailable; the optional E2EE
  passphrase is stored only in the OS keychain (saving fails without a keyring, no
  local plaintext fallback).
- **Deep link:** `clash://` profile import links.
- **File access:** app data directory plus explicit user-chosen files/folders
  (import/export, local backup folder, log export, local GeoData import).

## Local data and retention

| Store                                                                                                        | Content                                                                           | Retention / cleanup                                                                                                                                                                                                                                            |
| ------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `settings.json`, `overrides.json`, `profiles.json`, `profiles/`, `sources.json`, `sources/`, `ui-state.json` | Config, profiles, overrides, remote rule sources, UI state                        | Until user deletes/changes it or removes app data                                                                                                                                                                                                              |
| `traffic.db`                                                                                                 | Daily/15-minute/per-dimension traffic aggregates                                  | Automatic prune older than 365 days once per local day; manual clear all                                                                                                                                                                                       |
| `health.db`                                                                                                  | Node health samples                                                               | Automatic prune older than 7 days (`node_health.rs` `RETENTION_MS`)                                                                                                                                                                                            |
| `logs/mihomo.log`, `mihomo-YYYYMMDD.log`, service log                                                        | App/core logs                                                                     | Daily local-calendar rotation; archives older than retention (default 7 days, clamp 1–365) deleted; mode 0600; redacted/truncated; no per-file size cap                                                                                                        |
| `crash.log`                                                                                                  | Local panic lines                                                                 | Redacted, 8 KiB per line, mode 0600, cleared with logs                                                                                                                                                                                                         |
| `geoip.metadb`, `geosite.dat`, `ASN.mmdb`                                                                    | Geo databases                                                                     | Replaced on update; removed with app data                                                                                                                                                                                                                      |
| `backup.json`, `backup-local/`, snapshots                                                                    | Backups (exclude device/volatile state/controller secrets/UI/derived stats/cache) | Per configured backup policy; channel secrets in keychain (local app-data fallback in this 0600 file when keyring unavailable); `backup.json` stores channel config, status metadata, and a passphrase-presence marker; E2EE passphrase lives only in keychain |

## Verification

- `privacy_policy_discloses_all_production_external_hosts`
- `webview_csp_cannot_connect_to_external_hosts`
- `frontend_has_no_direct_network_apis`
- `dependency_manifests_contain_no_telemetry_sdks`
- `scanner_extracts_public_ipv4_and_filters_non_external_ranges`
- `host_disclosure_requires_strict_normalized_template_match`
- `config_endpoint_hosts_are_extracted_from_updater_endpoints`
- `frontend_network_scan_handles_whitespace_and_word_boundaries`
- `prune_traffic_history_deletes_only_rows_older_than_retention`
- `prune_traffic_history_keeps_recent_data_loadable`
- `daily_prune_state_attempts_until_success_and_dedups_errors`
- `prune_traffic_history_fails_without_panicking_and_succeeds_after_repair`

Commands run for this audit:

- `pnpm lint:comments`
- `cargo test --manifest-path src-tauri/Cargo.toml`
- `RUSTFLAGS="-D warnings" cargo check --release --all-targets --manifest-path src-tauri/Cargo.toml`
- `pnpm format:check`

## Residual blind spots

- OS-level DNS resolution, system proxy state outside the app, and packets handled by
  the Mihomo core/OS TUN stack are not captured or inspected by Vanta; this audit is
  static code/config verification plus unit tests, not a runtime traffic capture.
- The Mihomo core contacts nodes, DNS servers, and rule providers from the active
  profile; those destinations are user/profile-controlled and not enumerated in
  `PRIVACY.md`.
- User-configured remote profiles, remote rule packs, WebDAV/S3 endpoints, and backup
  destinations are arbitrary URLs chosen by the user and are not fixed third-party hosts.
- Development builds intentionally allow local Vite origins in `devCsp`; production
  builds do not.
- Log files still have no same-day size cap (documented accepted trade-off).
- Traffic prune completion is tracked per running process (`DailyPruneState` in memory), so a restart on the same local day re-runs the idempotent prune once.
- If the OS keychain is unavailable, backup channel secrets fall back to local app-data
  storage; the E2EE passphrase has no local fallback and cannot be saved without a
  keyring.
- This audit did not perform live network interception or packet capture; endpoint
  inventory comes from production source scanning and code-path review.
