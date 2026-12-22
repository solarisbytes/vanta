# 0010 — Core and app update verification

- Status: Accepted

## Context

Vanta ships a bundled Mihomo sidecar and can auto-update both the core and the
desktop app. A corrupted, unsigned, or incompatible binary must never replace a
working one, and updates must not require writing inside the signed app bundle.

## Decision

- The bundled sidecar makes first launch work offline; `discover_mihomo_binary`
  prefers an auto-updated `<appData>/bin/mihomo-<triple>` and falls back to the
  bundled sidecar.
- Core updates stage outside the app bundle, verify `-v` and `-t`, and keep the
  previous binary as `.prev` for rollback.
- The signed core manifest is verified with the pinned Minisign public key
  (kept in sync with `plugins.updater.pubkey`); archives are SHA-256 checked.
- Desktop app updates use `tauri-plugin-updater` against the signed Release
  `latest.json`; installing requires an app restart.
- With no binary at all, `CoreManager::ensure_core_installed` downloads on demand.

## Consequences

- Never commit the updater private key.
- Update settings live in `coreAutoUpdate` / `coreUpdateIntervalHours` and
  `appAutoCheck` / `appAutoCheckIntervalHours`.
- Update failures must leave the previous binary runnable.

## References

- `src-tauri/src/core/core_updater.rs`
- `src-tauri/src/core/app_updater.rs`
- `src-tauri/src/core/manager.rs`
- `AGENTS.md` — Core provisioning & auto-update / Desktop app updates
