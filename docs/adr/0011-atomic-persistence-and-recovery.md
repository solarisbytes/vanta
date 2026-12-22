# 0011 — Atomic persistence and recovery

- Status: Accepted

## Context

Vanta persists settings, profiles, overrides, snapshots, traffic stats, and
backup configuration. A crash or failed write mid-file must not leave a
half-written primary file that bricks startup or silently loses user data.

## Decision

- Write UTF-8 files atomically via a sibling temporary file, `sync_all`, and
  rename.
- On load, recover a corrupt primary file from `.bak` when possible and quarantine
  the corrupt primary instead of overwriting it.
- Preserve the exact raw override/profile file so a failed reload can restore it
  byte-for-byte, including legacy or corrupt content that cannot be represented
  as v2.
- Backup config secret semantics: updating without a secret keeps the stored one;
  switching backup kind drops the previous kind's secret; folder backups need no
  secret; unchanged fallback plaintext persists as-is.

## Consequences

- New persisted files must follow the temp + sync + rename pattern.
- Recovery paths must not delete the last known-good copy.
- Tests for persistence should cover corrupt primary, backup restore, and failed
  rename cleanup.

## References

- `src-tauri/src/core/storage.rs`
- `src-tauri/src/core/profile_store.rs`
- `src-tauri/src/core/snapshot.rs`
- `src-tauri/src/core/backup/config.rs`
