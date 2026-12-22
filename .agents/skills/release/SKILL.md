---
name: release
description: Cut and verify a Vanta desktop release — bump version, commit, create the annotated vX.Y.Z tag, push, and confirm the GitHub Release workflow published every asset. Use when asked to tag/push a release or ship a new version.
---

# Release a New Version

Pushing a `v*` tag triggers `.github/workflows/release.yml`, which builds macOS
(arm64/x64), Linux x64 and Windows x64 bundles, keeps the Release as a **draft**
until all assets exist, then publishes it as Latest.

## Steps

1. **Preflight**
   - Ensure the working tree is clean and `main` matches `origin/main` (`git status -sb`, `git fetch origin --tags`).
   - Confirm CI is green for the commits being released (`gh run list -L 5`).
   - Release secrets must be configured on the repo: `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (required). `VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET` are optional (release logs a warning and ships without the built-in Google Drive client if absent). Apple Developer ID signing secrets (`VANTA_APPLE_TEAM_ID` or `APPLE_TEAM_ID`, `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`) are optional too: when all are absent the macOS build warns and ships unsigned (privileged TUN service is unavailable there); a partial configuration fails the workflow.
   - If `VERSION=` in `scripts/fetch-mihomo.sh` was bumped, update the pinned hashes in `scripts/mihomo-checksums.txt`; the `core-manifest` job fails on any SHA-256 mismatch.

2. **Choose the version** (semver, matching the existing `vX.Y.Z` tags)
   - `feat(...)` since the last tag → minor bump (e.g. `0.2.1` → `0.3.0`)
   - only `fix(...)` / `chore(...)` / docs → patch bump (e.g. `0.2.1` → `0.2.2`)

3. **Bump the version in all four files** (they must stay in lockstep)
   - `package.json` → `"version"`
   - `src-tauri/Cargo.toml` → `[package] version`
   - `src-tauri/Cargo.lock` → the `name = "vanta"` package entry only
   - `src-tauri/tauri.conf.json` → top-level `"version"`

   Verify nothing is left behind:

   ```bash
   grep -rn '<previous-version>' package.json src-tauri/Cargo.toml src-tauri/tauri.conf.json
   grep -n -A1 'name = "vanta"' src-tauri/Cargo.lock
   ```

   README docs intentionally use the `vX.Y.Z` placeholder and the default
   install command tracks the latest Release, so no doc version edits should be
   needed. Still check nothing concrete slipped in:

   ```bash
   grep -rn 'v[0-9]\+\.[0-9]\+\.[0-9]\+' README.md README.zh-CN.md CONTRIBUTING.md
   ```

4. **Commit, tag, push**

   ```bash
   git add package.json src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json
   git commit -m "chore(release): set version to X.Y.Z"
   git tag -a vX.Y.Z -m "Vanta vX.Y.Z"
   git push origin main
   git push origin vX.Y.Z
   ```

   The tag must be annotated (`-a -m`) like previous releases.

5. **Verify the Release workflow**
   - Watch it: `gh run watch` or `gh run list -L 3`.
   - Both the `CI` workflow (main push) and the `Release` workflow (tag push) should succeed.
   - Confirm the published release and required assets:
     ```bash
     gh release view vX.Y.Z --json isDraft,isLatest,tagName,assets --jq '{isDraft,isLatest,tagName,assets:[.assets[].name]}'
     ```
     Required: `latest.json`, `core-manifest.json`, `core-manifest.json.sig`, `SHA256SUMS`, plus per-platform bundles and updater signatures.
   - `isDraft` must be `false` and `isLatest` `true`. If any required asset is missing, the `core-manifest` job leaves the release as a draft — fix the cause and re-run the workflow for the existing tag (`gh workflow run release.yml -f tag=vX.Y.Z`).

## Notes

- Release notes are generated in CI from commit subjects in `<previous-tag>..<tag>`
  (skipping `chore(release):` commits) and passed to tauri-action as `releaseBody`;
  that body is also what `latest.json` carries as `notes` for the in-app updater.
  The workflow also applies the notes to the draft body explicitly so re-runs
  update it. Keep commit subjects user-readable because they end up in the update
  dialog.
- Never commit the updater private key (`.tauri/` is local-only); CI injects it via secrets. `plugins.updater.pubkey` in `src-tauri/tauri.conf.json` must match the release signing key.
- Do not delete and re-push a tag that already has a published Release unless intentionally re-cutting it; prefer `gh workflow run release.yml -f tag=vX.Y.Z` to rebuild.
- Local release builds use `pnpm tauri:build` (`scripts/tauri-build.sh` loads `.tauri/vanta-updater.key` automatically); `pnpm install:local` builds and installs to `/Applications`.
