# 0009 — Policy legacy compatibility

- Status: Accepted

## Context

Policy data moved from v1 snapshots to the v2 policy model. Existing users may
still have legacy settings, v1 snapshots, v1 override files, or legacy v2
single-select fields. A rollback or failed migration must not silently discard
pre-migration overrides.

## Decision

- Read legacy v1 schemas only for migration and old snapshot reading; write only
  v2 going forward.
- Keep legacy v2 single-select fields accepted on read for seamless upgrade.
- Preserve a still-unmigrated legacy v1 file in snapshots so restore can migrate
  it against the snapshot's own topology.
- Restore a legacy v1 snapshot verbatim as v1 JSON so rollback never drops
  pre-migration overrides.
- Auto-migrate legacy single-profile `settings.json` into composition.

## Consequences

- Legacy readers must stay until the supported upgrade window ends.
- New fields must not reintroduce legacy shapes into write paths.
- Migration diagnostics are part of the compatibility contract.

## References

- `src-tauri/src/core/models/policy.rs`
- `src-tauri/src/core/policy/migrate.rs`
- `src-tauri/src/core/snapshot.rs`
- `src-tauri/src/core/models/app.rs`
