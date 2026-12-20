---
description: Rust, Tauri 2, Mihomo Sidecar, and system proxy conventions (src-tauri/**)
---

# Rust & Tauri 2 Backend Rules (`src-tauri/**`)

## Module Boundaries

- `src-tauri/src/commands/`: Thin IPC handlers only (validate input, delegate to `core/` or `platform/`, emit Tauri events).
- `src-tauri/src/core/`: Business logic grouped by concern, non-exhaustive: `manager.rs` (orchestration), `config_engine.rs` / `composer.rs` / `effective_config.rs` (config synthesis), `profile_store.rs`, `backup/`, `core_updater.rs`, `app_updater.rs`, `geodata.rs`, `scheduler.rs`, `policy/`, `models/`, `i18n.rs`, `logging.rs`, `traffic_stats.rs`, `tray.rs`, `paths.rs`. Follow the neighbouring modules and their tests when adding a new one.
- `src-tauri/src/platform/`: Cross-platform OS adapters (`system_proxy.rs`, `service.rs`, `autostart.rs`), keeping macOS-specific code behind `#[cfg(target_os = "macos")]`.

## Localisation

- Frontend strings go through `react-i18next` only. Backend strings (IPC errors, warnings, tray, daemon responses) are localised on the Rust side with `t!("dotted.key", arg = value)` from `core::i18n`, mirroring the frontend's key-based JSON locale approach.
- Translations live in `src-tauri/locales/zh-CN.json` and `en-US.json` (nested JSON, embedded at compile time). Never hardcode a user-facing literal in Rust (log lines such as `eprintln!` are exempt); add a key to both locale files. Missing keys fall back to `zh-CN`, then to the key itself.
- Placeholders use the i18next `{{name}}` syntax and must match between `zh-CN` and `en-US`. `locale_files_share_keys_and_placeholders` enforces key parity, non-empty values, and placeholder parity; `source_message_keys_exist_in_locales` scans `src-tauri/src` for `t!` keys and fails on missing or unused entries. Pass `format!("{:?}", value)` explicitly for debug-formatted values.
- The active language mirrors `UiState::language` (set in `CoreManager::new`, tray updates, and forwarded to `vanta-service` per request in `platform/service.rs`); `set_language` is a no-op under `cfg(test)` so tests assert on the zh-CN strings. `i18n::with_language` overrides the language for the current thread only — used by the root daemon and tray rendering helpers so concurrent requests or explicit language arguments cannot interleave languages.
- Localise at render/read boundaries, never before persisting: `core_version` falls back to `t!("core.manager.coreNotRunning")` in `CoreManager::status`, startup warnings are stored as a structured `StartupWarning` list and rendered per status read, and traffic stats keep the stable `"未知"` database key with `localized_unknown` applied only at display boundaries.

## Concurrency, Errors & Security

- Return `Result<T, String>` from Tauri commands with concise, user-actionable error messages (localised via `t!`).
- Scope `std::sync::Mutex` locks tightly and release them before any `.await`; use `tokio::sync::Mutex` when state must be held across async operations.
- Bind Mihomo's `external-controller` strictly to `127.0.0.1` with a generated bearer `secret`, and keep `external-controller-cors.allow-origins` non-empty (release builds use a non-matching placeholder origin since the webview never calls the controller directly; debug builds keep the Vite dev origins).
- Update `src-tauri/capabilities/default.json` whenever adding new Tauri plugin or window permissions.

## Config Safety & Testing

- Synthesize `runtime.yaml` via pure functions in `config_engine.rs`, write to a temp file, validate with `mihomo -t`, and atomically rename before hot-reloading.
- Write `cargo test` unit tests for YAML merge/override logic and `Subscription-Userinfo` header parsing whenever modifying those paths.
