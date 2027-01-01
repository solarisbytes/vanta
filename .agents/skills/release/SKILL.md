---
name: release
description: Cut and verify a Vanta desktop release — bump version, commit, create the annotated vX.Y.Z tag, push, and confirm the GitHub Release workflow published every asset. Use when asked to tag/push a release or ship a new version.
---

# Release a New Version

Pushing a `v*` tag triggers `.github/workflows/release.yml`: builds macOS
(arm64/x64), Linux x64, Windows x64, keeps the Release as a draft until every
asset exists, then publishes it as Latest.

## Preflight

- Clean working tree; `main` matches `origin/main`; CI green (`gh run list -L 5`).
- Required secrets: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- Optional: `VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET`; Apple signing
  secrets must be all configured or all absent.
- If `VERSION=` in `scripts/fetch-mihomo.sh` changed, update
  `scripts/mihomo-checksums.txt`.

## Version Bump

Semver: `feat(...)` → minor; `fix(...)` / `chore(...)` / docs → patch.

Keep these four files in lockstep:

- `package.json` → `"version"`
- `src-tauri/Cargo.toml` → `[package] version`
- `src-tauri/Cargo.lock` → the `name = "vanta"` entry only
- `src-tauri/tauri.conf.json` → top-level `"version"`

```bash
grep -rn '<previous-version>' package.json src-tauri/Cargo.toml src-tauri/tauri.conf.json
grep -n -A1 'name = "vanta"' src-tauri/Cargo.lock
grep -rn 'v[0-9]\+\.[0-9]\+\.[0-9]\+' README.md README.zh-CN.md CONTRIBUTING.md
```

## Commit, Tag, Push

```bash
git add package.json src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json
git commit -m "chore(release): set version to X.Y.Z"
git tag -a vX.Y.Z -m "Vanta vX.Y.Z"
git push origin main
git push origin vX.Y.Z
```

## Verify Release

```bash
gh run watch
gh release view vX.Y.Z --json isDraft,isLatest,tagName,assets \
  --jq '{isDraft,isLatest,tagName,assets:[.assets[].name]}'
```

Required assets: `latest.json`, `core-manifest.json`, `core-manifest.json.sig`,
`SHA256SUMS`, plus per-platform bundles and updater signatures. `isDraft` must be
`false`, `isLatest` `true`. If an asset is missing, fix the cause and re-run
`gh workflow run release.yml -f tag=vX.Y.Z`.

Notes:

- Release notes are generated from user-readable commit subjects; do not rewrite
  published tags unless intentionally re-cutting.
- Never commit the updater private key (`.tauri/` is local-only). `plugins.updater.pubkey`
  in `src-tauri/tauri.conf.json` must match the release signing key.
- If GitHub-hosted macOS runners are unavailable, use the self-hosted runner setup
  or the manual macOS fallback in `docs/self-hosted-macos-runner.md`.
