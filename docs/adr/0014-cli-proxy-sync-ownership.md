# 0014 — CLI proxy sync ownership and network sensor boundaries

- Status: Accepted
- Supersedes: —

## Context

Developers switch between terminal proxy env vars, OS system proxy, TUN, and
corporate networks. Vanta can observe its own proxy endpoints, the OS proxy and
TUN interfaces, but it cannot read environment variables of already-open
terminal sessions. Writing Git/npm/Docker/Homebrew proxy settings also risks
clobbering user configuration, so every write needs an explicit ownership and
rollback contract. Egress IP probing must stay user-triggered and must not add
third-party IP reputation lookups.

## Decision

- `core/proxy_sensor.rs` reports a read-only sensor snapshot: observed OS proxy
  (`SystemProxyManager::probe_os`), runtime TUN config plus enumerated `utun` /
  `tun` / `wintun` interface presence, shell startup-file detection, and per-tool
  CLI proxy state.
- Terminal detection parses the shell startup file only; it never claims to
  observe live terminal sessions. Shell changes take effect in new terminals.
- Egress IP lookup reuses `run_egress_diagnostics` (local mixed port, local
  `ASN.mmdb`), runs only on explicit user action, and is not persisted.
- CLI sync supports an allowlist (`git`, `npm`, `docker`, `homebrew`). The
  backend validates the host as an IP address or `localhost`, uses the
  authoritative `mixed_port` from settings, and writes file-based targets
  atomically; Git edits go through `git config --file` with the previous raw
  file restored on failure.
- Ownership is stored in `<appData>/cli-proxy-owner.json` through
  `JsonFile::secret` (0600) and removed with its `.bak` once empty. Clearing
  restores only the previous values recorded at apply time, and only when the
  current config still matches Vanta's applied URL; re-applying preserves the
  original pre-Vanta snapshot. If the user edited the config meanwhile, Vanta
  leaves it untouched and drops ownership.
- Atomic writes preserve an existing target's permissions and follow symlinks
  to their target instead of replacing the link. Malformed Docker JSON fails
  closed on both apply and clear, retaining ownership until the file is valid.
- Homebrew uses a marked managed block in the shell startup file and records
  that exact path in ownership so clear works even if `SHELL` changes. Docker
  edits only `proxies.default.httpProxy` / `httpsProxy` in the user-level
  `~/.docker/config.json`. Nothing is auto-cleared on app exit.
- TUN takeover is only reported active when the core is running, runtime TUN is
  enabled, and a matching virtual interface is present.

## Consequences

- New CLI tools must follow the same allowlist, host validation, atomic write,
  ownership record, and external-edit-wins clear semantics.
- Invalid Docker JSON or an unreadable config fails closed and is never
  overwritten.
- Sensor UI must not present shell startup-file inspection as live terminal
  environment detection.

## References

- `src-tauri/src/core/cli_proxy.rs`
- `src-tauri/src/core/proxy_sensor.rs`
- `src-tauri/src/core/models/proxy_sensor.rs`
- `src-tauri/src/core/diagnostics.rs`
- `src/components/network/ProxyToolkitDrawer.tsx`
