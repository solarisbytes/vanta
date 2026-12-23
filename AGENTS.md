# Vanta Mihomo Desktop Client — Agent Guidelines

Tauri 2 (2.12.x) + React 19 + TypeScript + Tailwind CSS v4 desktop client managing a bundled Mihomo (Clash.Meta) sidecar core with self-update. Architecture is cross-platform; macOS experience is the primary polish target.

## Tool & Execution Efficiency

- **Read and search in parallel**: identify all likely relevant files (source + tests + types/config) upfront and read them in one turn; combine related `grep`/`find` queries instead of searching sequentially.
- **Targeted reads**: for files >300 lines, inspect structure or search first, then read only the needed line ranges (`offset`/`limit`).
- **Edit and verify together**: batch independent edits in one turn (multiple `edits` per file, `codemode` for independent tool calls), then run the fastest relevant check (typecheck, lint, targeted test).
- **No blind retries**: on failure, analyze the exact error output and fix the root cause before re-running — never repeat an identical failing call.
- **Concise output**: skip conversational preambles, step-by-step narration before tool calls, and repetitive post-action summaries. State changed files and verification results.
- These rules optimize turn count only; they never justify skipping the Verification Gate or test coverage.

## Architectural Invariants

- **Immutable raw profiles**: `profiles/<id>.yaml` stays untouched by user overrides. `ConfigEngine` synthesizes `runtime.yaml` from `settings.json` + active profile + `overrides.json`, validates it with `mihomo -t`, and atomically swaps it before hot-reloading.
- **Clean lifecycle**: Terminate the managed `mihomo` child process and restore any system proxy enabled by Vanta on app exit.
- **IPC contract**: Rust command payloads use `#[serde(rename_all = "camelCase")]` matching `src/types/vanta.ts`; all frontend IPC goes through `src/services/tauri.ts` with safe fallbacks in plain-browser `vite dev`.
- **No binaries in Git**: `src-tauri/binaries/mihomo-*` is gitignored yet must exist before any `cargo check`/`cargo build`/`cargo test`, because `tauri-build` validates `bundle.externalBin` inside `build.rs`. `pnpm fetch:mihomo` prepares it locally; CI uses the composite action `.github/actions/prepare-mihomo`, which caches the SHA-256-verified archive under `.cache/mihomo`.
- **Core provisioning & auto-update**: The bundled sidecar makes first launch work without downloading the core. `discover_mihomo_binary` prefers an auto-updated `<appData>/bin/mihomo-<triple>` and falls back to the bundled sidecar; `core/core_updater.rs` stages updates outside the signed app bundle, verifies them with `-v` and `-t`, keeps the previous binary as `.prev`, and rolls back if the new core fails to start. With no binary at all, `CoreManager::ensure_core_installed` downloads on demand. Settings: `coreAutoUpdate` / `coreUpdateIntervalHours`. On macOS, TUN runs a root-owned copy of the core at `/Library/Application Support/Vanta/bin/mihomo` that the service executes; a core update with TUN on promotes the verified binary to that copy in the same run (`platform/service.rs::replace_installed_core`, one admin prompt) and keeps both copies in sync — with TUN off it only updates the app-managed copy and the service copy is re-synced lazily when TUN is enabled again.
- **Desktop app updates**: `core/app_updater.rs` wraps `tauri-plugin-updater` against the signed Release `latest.json`; `plugins.updater.pubkey` must match the release signing key (never commit the private key). Installing requires an app restart. Settings: `appAutoCheck` / `appAutoCheckIntervalHours`.
- **Geo databases**: `geoip.metadb` / `geosite.dat` (plus `ASN.mmdb` for `IP-ASN` / `SRC-IP-ASN` rules) are never bundled and only download **after** the core connects, through `127.0.0.1:<mixed_port>`. While they are missing, `CoreManager` strips only the geo-dependent rules/DNS filters to bootstrap Mihomo, downloads through the running proxy (serialized by `geodata_lock`), then hot-reloads the full config. Scheduler refreshes and Settings → Geo data → Check for updates both require a running core. Settings: `geodataAutoUpdate` / `geodataUpdateIntervalHours`.

## Context Pointers (Read Before Editing)

- `src/**` (UI, Tailwind tokens, pages, Zustand stores) → `.agents/rules/frontend-ui.md`.
- `src-tauri/**` (CoreManager, ConfigEngine, system proxy, tray, Tauri commands) → `.agents/rules/rust-tauri.md`.
- Developing a requirement end-to-end (task split → subagent implementation → audit → fix → simplify → commit) → `.agents/skills/develop-feature/SKILL.md`.
- Adding or changing a Tauri IPC command or event end-to-end → `.agents/skills/add-tauri-ipc/SKILL.md`.
- Auditing a feature, commit, or roadmap phase against requirements and system invariants (after ordinary code review) → `.agents/skills/first-principles-audit/SKILL.md`.
- Auditing or deleting low-value code comments (tautology/stale/excuse vs. decision records) → `.agents/skills/delete-comment/SKILL.md`. Architectural decisions live in `docs/adr/`; narrative rationale comments should be moved there instead of kept in code.
- Cutting/pushing a release (version bump, tag, Release workflow verification) → `.agents/skills/release/SKILL.md`.
- Plugins, capabilities, permissions, CSP, remote content → `.agents/skills/tauri-security/SKILL.md`. The project runs Tauri 2.12.x, so ignore 2.13+ only APIs; this skill is managed by the skills installer (`skills-lock.json`) — update it by reinstalling, never hand-edit.

## Local Commands

- `pnpm tauri:dev` — fetch the sidecar, then run the app in dev mode.
- `pnpm fetch:mihomo` — download/refresh `src-tauri/binaries/mihomo-<triple>` (pass `--force` to re-download).
- `pnpm tauri:build` — build the release bundle for the current platform.
- `pnpm install:local` — build and install the app into `/Applications` (macOS).
- `pnpm format` / `pnpm format:check` — Prettier + `cargo fmt`.
- `pnpm lint:comments` — ratchet check for narrative comments against `.comment-baseline.json`; lower the baseline after deleting comments with `node scripts/check-comments.mjs --update`.

## Verification Gate (Definition of Done)

Run every applicable check before reporting completion:

- Frontend (`src/**`): `pnpm build` (`tsc --noEmit && vite build`) and `pnpm test` (Vitest + Testing Library) pass with zero errors.
- Comments: `pnpm lint:comments` passes; new narrative comments must be deleted or moved into `docs/adr/`.
- Backend (`src-tauri/**`): on a fresh checkout run `pnpm fetch:mihomo` first, then `cargo check --manifest-path src-tauri/Cargo.toml` and `cargo test --manifest-path src-tauri/Cargo.toml` pass with zero errors.
  - CI additionally runs `RUSTFLAGS="-D warnings" cargo check --release --all-targets`; reproduce it locally with the same env so warning-only failures are caught before pushing.
  - Data-plane tests (`rule_verify.rs`) silently skip when no Mihomo binary is found; set `REQUIRE_MIHOMO_TESTS=1` to make a missing binary fail.
- Formatting: `pnpm format:check`.
- CI sidecar rule: any CI job that runs `cargo check`/`cargo build`/`cargo test` must run the composite action `.github/actions/prepare-mihomo` first.

## Formatting & Git Hooks

- `pnpm install` installs the Husky pre-commit hook (via `prepare`). The hook runs `lint-staged`, which formats staged frontend/config files with Prettier and staged Rust files with rustfmt, then re-stages the result.
- Prettier settings live in `.prettierrc.json`; generated/vendor paths are excluded in `.prettierignore`.
- Use `HUSKY=0 git commit ...` only when intentionally bypassing the hook.
