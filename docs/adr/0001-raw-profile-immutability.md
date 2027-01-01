# 0001 — Raw profiles stay immutable

- Status: Accepted

## Context

Users import and edit profiles, but the app also applies generated overrides,
settings, and policy configuration. Rewriting the imported YAML in place would
lose the original bytes and make rollback, re-synthesis, and bug reports
unreliable.

## Decision

`profiles/<id>.yaml` is immutable raw input for runtime configuration: settings,
overrides, and policy edits must never be written back into it. Explicit local-profile
YAML authoring (`save_profile_yaml`) and subscription import/refresh/rollback writes
are source-input updates, not runtime mutations. `ConfigEngine` synthesizes
`runtime.yaml` from `settings.json`, the active profile, and `overrides.json`,
validates it with `mihomo -t`, then atomically swaps and hot-reloads it.

## Consequences

- Every runtime change goes through synthesis rather than editing profiles.
- A failed synthesis or validation must leave the previous runtime config intact.
- Backup/restore and snapshot code must preserve raw profile bytes verbatim.

## References

- `src-tauri/src/core/config_engine.rs`
- `src-tauri/src/core/composer.rs`
- `AGENTS.md` — Fatal Red Lines
