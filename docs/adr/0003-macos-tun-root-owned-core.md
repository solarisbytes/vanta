# 0003 — macOS TUN runs a root-owned core copy

- Status: Accepted

## Context

TUN mode needs elevated privileges. Running the whole app as root is unacceptable,
and executing a binary from the user-writable app bundle with root privileges is a
trust-boundary violation.

## Decision

On macOS the privileged service executes a root-owned copy at
`/Library/Application Support/Vanta/bin/mihomo`. `discover_mihomo_binary` prefers
an auto-updated `<appData>/bin/mihomo-<triple>` and falls back to the bundled
sidecar. A core update with TUN enabled verifies the new binary, then promotes it
to the root-owned copy in the same run via `platform/service.rs::replace_installed_core`
(one admin prompt), keeping both copies in sync. With TUN off, only the
app-managed copy is updated and the service copy is re-synced lazily when TUN is
enabled again.

## Consequences

- Core updates must verify with `-v` and `-t` and keep the previous binary as
  `.prev` for rollback.
- The privileged service must never execute a user-writable binary.
- Enabling TUN may trigger one admin prompt to sync the service copy.

## References

- `src-tauri/src/platform/service.rs`
- `src-tauri/src/core/core_updater.rs`
- `src-tauri/src/core/manager.rs`
- `AGENTS.md` — Core provisioning & auto-update
