# AGENTS.md

## Commands

```bash
pnpm install
pnpm fetch:mihomo          # fresh checkout: before any cargo check/build/test
pnpm typecheck             # tsc --noEmit
pnpm build                 # tsc --noEmit && vite build
pnpm test                  # full Vitest suite
pnpm lint:arch             # frontend boundaries, IPC boundary, repo/workflow guards
pnpm lint:comments         # narrative comment budget
pnpm format:check          # Prettier + rustfmt
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
RUSTFLAGS="-D warnings" cargo check --release --all-targets --manifest-path src-tauri/Cargo.toml
```

## Fatal Red Lines (3)

1. **Raw profiles are immutable inputs**: never rewrite `profiles/<id>.yaml` to apply settings, overrides, or runtime edits (explicit local-profile YAML authoring and subscription fetch/rollback writes are source-input updates). All runtime configuration changes must go through ConfigEngine synthesis of `runtime.yaml`, `mihomo -t` validation, atomic replace, then hot reload.
2. **Lifecycle is single-writer**: all settings/config/runtime mutations go through `CoreManager` locks and the atomic apply pipeline. On exit, terminate the managed `mihomo` process and restore any system proxy enabled by Vanta.
3. **Never weaken trust checks**: verify Mihomo/app update artifacts and signatures, verify cores with `-v`/`-t`, and execute only the root-owned macOS copy for TUN. Never commit private keys, tokens, secrets, or binaries.

## Acceptance

`pnpm verify` is the fast fail-fast gate (<30s): typecheck → `lint:arch` → `lint:comments` → core unit tests.

For `src-tauri/**`, release, or pre-push, run the single complete gate: `pnpm verify:all`. CI runs the same checks plus full `pnpm test` and prepares the pinned Sidecar before every cargo job.
