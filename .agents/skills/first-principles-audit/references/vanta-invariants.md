# Vanta Audit Invariants & Historical Regression Catalog

Load this reference alongside `AGENTS.md`, `.agents/rules/rust-tauri.md`, `.agents/rules/frontend-ui.md`, and `docs/feature-roadmap-design.md` when auditing Vanta changes.

Do not treat this file as a substitute for deriving failure modes from the target change itself; use it to verify Vanta-specific contracts and avoid repeating known regression classes.

## Cross-Layer Audit Checks (Beyond `AGENTS.md` Baseline)

Baseline invariants already live in `AGENTS.md` (immutable raw profiles, clean exit lifecycle, IPC camelCase contract, sidecar/core auto-update, app updater, proxy-bootstrapped GeoData, verification gate). Audit these additional cross-layer contracts whenever touched:

- **Single write pipeline**: Background tasks, tray handlers, and schedulers must mutate settings or trigger reloads exclusively through `CoreManager` locks and the atomic apply pipeline — never write `settings.json` or `runtime.yaml` directly, and never let background ticks override an explicit `user_stopped` state or silently clobber OS system proxy drift.
- **Locking & async safety**: Verify `std::sync::Mutex` guards are dropped before any `.await`; check lock ordering across `CoreManager`, `scheduler`, tray callbacks, and `platform/service.rs`.
- **Full settings propagation chain**: Any new or modified setting must stay consistent across `AppSettings`, `AppSettingsView`, `SettingsPatch::validate`, `sanitized`, `src/types/vanta.ts`, `src/services/tauri.ts`, Settings UI, settings search, both `zh-CN` / `en-US` locale files (frontend + Rust `t!`), and legacy deserialization tests (`#[serde(default)]`).
- **Sensitive data & E2EE lifecycle**: Redact tokens, node credentials, passphrases, and authenticated URLs (`without_url()`) across logs, errors, previews, effective config, and diagnostics. Enforce fail-closed E2EE (reject plaintext downgrade when enabled), isolated Keychain slots, memory zeroization of plaintext buffers, and clearing sensitive React state after use. Exclude volatile state files (such as `alert-state`) from backups.
- **Privileged TUN service (`vanta-service`)**: Verify root-owned binary path enforcement, SHA-256 verification before execution, socket permissions and peer UID checks, safe argument quoting, lazy/active sync on core updates, and backward-compatible per-platform wire protocol handling.
- **GeoData local import & rollback**: Verify filename, regular-file, size, and non-empty validation, staging via temp file, `.prev` backup, real Mihomo core validation (not silent fallback when binary is absent), and rollback that restores **both** files and running core state.
- **Data-plane & routing semantics**: Verify rule ordering and guard-rule layering, CIDR host-bit canonicalization, rejection of IP literals in domain bypasses, IPv6 Fake-IP handling, proxy fallback behavior (e.g. direct fallback on proxy 502–504), and `delay_test_url` / bypass propagation into synthesized configs and OS proxy settings.
- **Cross-platform gates & test honesty**: Keep OS-specific crates under `[target.'cfg(...)'.dependencies]`. Verify runtime capability probes (e.g. Linux `/dev/net/tun`, `systemd`, `pkexec`) instead of relying solely on `cfg!`. Note that `rule_verify.rs` silently skips without a Mihomo binary unless `REQUIRE_MIHOMO_TESTS=1` is set.

## Historical Regression Anti-Patterns (P0 / P1)

Check whether the audited change introduces any variant of these previously observed failure classes:

| Failure Class                     | Concrete Prior Manifestation                                                                                                |
| --------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| Ignored validation result         | Ignoring a `false` return from `validate_candidate_yaml` and continuing to commit or reload                                 |
| Partial rollback                  | Restoring `.prev` files on failure without restarting or reconciling the running core/runtime state                         |
| Silent background failure         | Logging scheduled/auto-backup errors with `eprintln!` only, with no persisted status or user alert                          |
| Secret echo across IPC            | Returning raw node credentials or secrets to the WebView during preview instead of keeping them behind one-shot Rust tokens |
| WebView CSP mismatch              | Using `blob:` URLs or assets blocked by Tauri's production CSP while passing in jsdom/dev                                   |
| Empty-dimension early return      | Returning early when grouped rows are empty and hiding unattributed traffic or required summary metrics                     |
| Incomplete cardinality capping    | Bounding only some map/dimension keys in memory while leaving other keys unbounded in hot loops                             |
| `cfg!` masquerading as capability | Reporting `tun_supported` or feature availability from compile-time target OS instead of runtime device/tool probes         |
| Re-baselining on partial payloads | Treating truncated or partial controller responses as authoritative totals and corrupting cumulative stats                  |
| Duplicate user notifications      | Emitting both OS notifications and in-app alerts simultaneously instead of falling back on OS failure                       |
| Happy-path-only tests             | Asserting command/script strings or happy paths without injecting validation failure, missing binary, or rollback triggers  |
