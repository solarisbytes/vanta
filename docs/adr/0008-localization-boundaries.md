# 0008 — Localization boundaries

- Status: Accepted

## Context

Frontend and backend both render localized strings, but persisted data must stay
language-independent so switching languages or reading old data does not corrupt
state. Concurrent requests and tray renders can otherwise interleave languages.

## Decision

- Frontend strings go through `react-i18next`; Rust strings go through
  `core::i18n` and the locale JSON files.
- Localize at render/read boundaries, never before persisting. Startup warnings
  are stored structurally and rendered per status read; traffic stats keep the
  stable `"未知"` database key with `localized_unknown` applied only at display.
- `i18n::with_language` overrides the language for the current thread only, used
  by the root daemon and tray rendering helpers.

## Consequences

- Adding a user-facing Rust string requires keys in both locale files.
- Locale parity tests must pass before merging.
- Persisted keys and IPC payloads must not embed translated text.

## References

- `src-tauri/src/core/i18n.rs`
- `src-tauri/src/core/traffic_stats.rs`
- `AGENTS.md` — Localisation
