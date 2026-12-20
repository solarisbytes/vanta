# Vanta Mihomo Desktop Client — Agent Guidelines

Tauri 2 + React 19 + TypeScript + Tailwind CSS v4 desktop client managing a bundled Mihomo (Clash.Meta) sidecar core with self-update. Architecture is cross-platform; macOS experience is the primary polish target.

## Architectural Invariants

- **Immutable raw profiles**: Keep `profiles/<id>.yaml` unmodified by user overrides. Synthesize `runtime.yaml` from `settings.json` + active profile + `overrides.json` via `ConfigEngine`, validate with `mihomo -t`, and atomically swap before hot-reloading Mihomo.
- **Clean lifecycle**: Terminate the managed `mihomo` child process and restore any system proxy enabled by Vanta on app exit.
- **IPC contract**: Serialize Rust command payloads with `#[serde(rename_all = "camelCase")]` matching `src/types/vanta.ts`. Route all frontend IPC calls through `src/services/tauri.ts` with safe fallbacks when running in a plain browser (`vite dev`).
- **No binaries in Git**: Keep `src-tauri/binaries/mihomo-*` out of version control. Release builds bundle the core as a Tauri `externalBin` sidecar; `./scripts/fetch-mihomo.sh` prepares the current platform's binary during build (`pnpm tauri:build` and the release workflow invoke it before building), so a build machine needs network access or a pre-fetched binary. Because `tauri-build` validates `bundle.externalBin` inside `build.rs`, **every CI job that runs `cargo check`/`cargo build`/`cargo test` must first run the composite action `.github/actions/prepare-mihomo`** (caches the SHA-256-verified archive under `.cache/mihomo` and extracts the sidecar).
- **Core provisioning & auto-update**: Release packages ship the Mihomo sidecar inside the app bundle, so first launch works without downloading the core. `discover_mihomo_binary` prefers an auto-updated binary in `<appData>/bin/mihomo-<triple>`; when absent it falls back to the bundled sidecar. Auto-updates download into `<appData>/bin` through `core/core_updater.rs`, are staged and verified with `-v` and `-t` before swapping, never write inside the signed app bundle, keep the previous binary as the sibling `.prev`, and roll back to it if the new core fails to start. If no binary is found at all (e.g. a dev build without the sidecar), `CoreManager::ensure_core_installed` downloads it on demand. Controlled by `coreAutoUpdate` / `coreUpdateIntervalHours` and the background scheduler.
- **Desktop app updates**: `core/app_updater.rs` wraps `tauri-plugin-updater` and reads the signed GitHub Release `latest.json`; `plugins.updater.pubkey` must match the signing key used by the release workflow. Never commit the private key. Update checks are controlled by `appAutoCheck` / `appAutoCheckIntervalHours`; installing requires an app restart to finish.
- **Geo databases**: `geoip.metadb` / `geosite.dat` (plus `ASN.mmdb` on demand when a profile uses `IP-ASN` / `SRC-IP-ASN` rules) are **never** bundled (neither in release nor dev builds) and are only downloaded **after** the proxy core is connected (via `127.0.0.1:<mixed_port>`). When a profile references `GEOIP` / `GEOSITE` / `IP-ASN` while the required databases are absent, `CoreManager` temporarily strips only the geo-dependent rules/DNS filters backed by missing files to bootstrap Mihomo, then downloads the required databases through the running proxy (serialized by `geodata_lock`) and hot-reloads the full config. The background scheduler refreshes them per `geodataAutoUpdate` / `geodataUpdateIntervalHours` only while the core is running (manual refresh via Settings → Geo data → Check for updates also requires the core to be connected).

## Context Pointers (Read Before Editing)

- Editing `src/**` (UI, Tailwind tokens, pages, Zustand stores) → read `.agents/rules/frontend-ui.md`.
- Editing `src-tauri/**` (CoreManager, ConfigEngine, system proxy, tray, Tauri commands) → read `.agents/rules/rust-tauri.md`.
- Adding or changing a Tauri IPC command end-to-end → follow `.agents/skills/add-tauri-ipc/SKILL.md`.

## Verification Gate (Definition of Done)

Every change must pass all applicable checks before reporting completion:

- Frontend (`src/**`): `pnpm build` (`tsc --noEmit && vite build`) passes with zero errors; `pnpm test` (Vitest + Testing Library) passes.
- Backend (`src-tauri/**`): `cargo check --manifest-path src-tauri/Cargo.toml` and `cargo test --manifest-path src-tauri/Cargo.toml` pass with zero errors.

## Formatting & Git Hooks

- `pnpm install` installs the Husky pre-commit hook (via `prepare`). The hook runs `lint-staged`, which formats staged frontend/config files with Prettier and staged Rust files with rustfmt, then re-stages the formatted result.
- Run `pnpm format` after bulk edits, or `pnpm format:check` to verify formatting. Prettier settings live in `.prettierrc.json`; generated/vendor paths are excluded in `.prettierignore`.
- Use `HUSKY=0 git commit ...` only when intentionally bypassing the hook.
