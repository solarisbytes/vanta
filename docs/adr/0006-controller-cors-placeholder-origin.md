# 0006 — Controller CORS placeholder origin

- Status: Accepted

## Context

Mihomo's `external-controller-cors.allow-origins` treats an empty list as `*`.
The webview no longer talks to the controller directly; all controller access goes
through Rust IPC. Leaving dev origins in shipped builds or an empty list would
widen the controller's browser attack surface.

## Decision

Always set a non-empty `allow-origins`. Debug builds allow the Vite dev origins;
release builds allow only `http://vanta.invalid`, a placeholder that never matches.
Bind the controller to `127.0.0.1` with a generated bearer secret.

## Consequences

- Any future direct webview-to-controller call must go through Rust IPC or
  deliberately revisit this ADR.
- Config synthesis must never emit an empty `allow-origins` array.

## References

- `src-tauri/src/core/config_engine.rs`
- `AGENTS.md` — Concurrency, Errors & Security
