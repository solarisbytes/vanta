# 0007 — Graceful shutdown sequence

- Status: Accepted

## Context

Shutdown must terminate the managed `mihomo` child process and restore any
system proxy that Vanta enabled. Doing that synchronously in `RunEvent::Exit`
would run after the async runtime is gone; doing nothing risks leaving the system
proxy pointing at a dead core.

## Decision

On `RunEvent::ExitRequested`, prevent exit once, unregister shortcuts, run
`CoreManager::shutdown_async()`, finish the shutdown gate, then re-request exit
(or restart for `RESTART_EXIT_CODE`). `RunEvent::Exit` keeps only a synchronous
safety net. The shutdown gate makes repeated requests idempotent.

## Consequences

- Cleanup steps must be idempotent and time-bounded.
- New background tasks must be cancellable from `shutdown_async`.
- Never move system-proxy restoration to an async task that outlives the runtime.

## References

- `src-tauri/src/lib.rs`
- `src-tauri/src/core/manager.rs`
- `AGENTS.md` — Clean lifecycle
