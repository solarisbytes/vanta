import { isTauriRuntime, patchUiState as ipcPatchUiState } from "@/services/tauri";
import type { LanguagePreference, PageId, ThemeMode, UiState, UiStatePatch } from "@/types/vanta";

export const UI_STATE_STORAGE_KEY = "vanta:ui-state";
export const VALID_THEMES = new Set<ThemeMode>(["system", "light", "dark"]);
export const VALID_LANGUAGES = new Set<LanguagePreference>(["system", "zh-CN", "en-US"]);
export const VALID_PAGES = new Set<PageId>([
  "dashboard",
  "proxies",
  "policies",
  "profiles",
  "connections",
  "traffic",
  "rules",
  "logs",
  "settings",
]);

declare global {
  interface Window {
    __VANTA_INITIAL_UI_STATE__?: Partial<UiState>;
  }
}

function readInitialUiState(): UiState {
  const fallback: UiState = {
    theme: "system",
    language: "system",
    sidebarCollapsed: false,
    activePage: "dashboard",
    onboardingCompleted: false,
  };
  if (typeof window === "undefined") return fallback;

  let raw: Partial<UiState> | undefined = window.__VANTA_INITIAL_UI_STATE__;
  if (!raw) {
    try {
      const saved = window.localStorage.getItem(UI_STATE_STORAGE_KEY);
      if (saved) raw = JSON.parse(saved) as Partial<UiState>;
    } catch {
      // Ignore malformed localStorage cache
    }
  }
  if (!raw || typeof raw !== "object") return fallback;

  return {
    theme: raw.theme && VALID_THEMES.has(raw.theme) ? raw.theme : fallback.theme,
    language: raw.language && VALID_LANGUAGES.has(raw.language) ? raw.language : fallback.language,
    sidebarCollapsed:
      typeof raw.sidebarCollapsed === "boolean" ? raw.sidebarCollapsed : fallback.sidebarCollapsed,
    activePage:
      raw.activePage && VALID_PAGES.has(raw.activePage) ? raw.activePage : fallback.activePage,
    onboardingCompleted:
      typeof raw.onboardingCompleted === "boolean"
        ? raw.onboardingCompleted
        : fallback.onboardingCompleted,
  };
}

export const INITIAL_UI_STATE = readInitialUiState();

let pendingUiPatch: UiStatePatch = {};
let uiPersistTimer: number | null = null;

export function persistUiStateDebounced(patch: UiStatePatch, snapshot: UiState) {
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(UI_STATE_STORAGE_KEY, JSON.stringify(snapshot));
    } catch {
      // Ignore storage quota errors
    }
  }
  if (!isTauriRuntime()) return;

  pendingUiPatch = { ...pendingUiPatch, ...patch };
  if (uiPersistTimer !== null) {
    window.clearTimeout(uiPersistTimer);
  }
  uiPersistTimer = window.setTimeout(() => {
    const toFlush = pendingUiPatch;
    pendingUiPatch = {};
    uiPersistTimer = null;
    void ipcPatchUiState(toFlush).catch(() => {
      // Class-D device preferences fail silently
    });
  }, 180);
}

/**
 * Send any pending UI-state patch immediately (cancelling the debounce timer).
 * Callers that must observe the backend change before the next IPC call (e.g. language
 * switch -> workspace diagnostics localization) should await this.
 */
export async function flushUiStatePatch(patch: UiStatePatch): Promise<void> {
  if (!isTauriRuntime()) return;
  pendingUiPatch = { ...pendingUiPatch, ...patch };
  if (uiPersistTimer !== null) {
    window.clearTimeout(uiPersistTimer);
    uiPersistTimer = null;
  }
  const toFlush = pendingUiPatch;
  pendingUiPatch = {};
  await ipcPatchUiState(toFlush).catch(() => {
    // Class-D device preferences fail silently
  });
}
