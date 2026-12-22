# 0002 — Geo database bootstrap order

- Status: Accepted

## Context

`geoip.metadb`, `geosite.dat`, and `ASN.mmdb` are not bundled, and Mihomo cannot
start with rules that reference databases that do not exist yet. The databases
also should not be downloaded directly by the app before the proxy is available.

## Decision

When the core connects for the first time and geo databases are missing,
`CoreManager` strips only the geo-dependent rules and DNS filters needed to
bootstrap, starts Mihomo, downloads the databases through
`127.0.0.1:<mixed_port>` while holding `geodata_lock`, then hot-reloads the full
configuration. Missing ASN data keeps working GEOIP/GEOSITE rules intact.

## Consequences

- Geo downloads and updates require a running core and go through the local proxy.
- Scheduler refreshes and manual “Check for updates” must not run without a core.
- Bootstrap configs are temporary and must never overwrite the raw profile.

## References

- `src-tauri/src/core/geodata.rs`
- `src-tauri/src/core/manager.rs`
- `AGENTS.md` — Geo databases
