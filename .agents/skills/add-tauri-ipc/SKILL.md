---
name: add-tauri-ipc
description: End-to-end checklist for adding or modifying a typed Tauri 2 IPC command across Rust (src-tauri) and TypeScript (src). Use whenever introducing a new invoke() command or event between frontend and backend.
---

# Add or Modify a Tauri 2 IPC Command

Follow these steps in order so Rust types, Tauri registration, TypeScript wrappers, and UI state stay in lockstep.

## Steps

1. **Define shared data models**
   - Add or update Rust structs in `src-tauri/src/core/models/` (or `src-tauri/src/commands/mod.rs`) with `#[derive(Debug, Clone, Serialize, Deserialize)]` and `#[serde(rename_all = "camelCase")]`.
   - Mirror the exact TypeScript interface in `src/types/vanta.ts`.

2. **Implement and register the Rust command**
   - Implement the `#[tauri::command]` handler in `src-tauri/src/commands/`, delegating business logic to `core/` or `platform/`.
   - Return `Result<T, String>` with user-readable errors and emit a Tauri event (`app.emit(...)`) if the change must stay synced with the system tray or multiple views.
   - Register the command in `tauri::generate_handler![...]` inside `src-tauri/src/lib.rs`.
   - Add any new user-facing backend strings to both `src-tauri/locales/zh-CN.json` and `en-US.json` (the Rust locale parity tests fail on missing or unused keys).
   - If the command uses a new Tauri plugin or window API, add the required permission to `src-tauri/capabilities/default.json`.

3. **Wrap in the typed frontend service**
   - Add a typed wrapper function in `src/services/tauri.ts` using `isTauriRuntime()` so plain-browser `vite dev` sessions fall back safely without throwing.
   - Wire the wrapper into `src/stores/useAppStore.ts` (or the target hook/page) with Toast error handling on failure.
   - Add any new frontend strings to both `src/i18n/locales/zh-CN.json` and `en-US.json`.

4. **Verify end-to-end compilation**
   - Run `pnpm build` (`tsc --noEmit && vite build`) and confirm zero TypeScript or Vite errors.
   - Run `cargo check --manifest-path src-tauri/Cargo.toml` (and `cargo test --manifest-path src-tauri/Cargo.toml` if business logic changed) and confirm zero errors.
