import { isTauriRuntime } from "@/services/tauri";

/**
 * Best-effort visibility check for the main app window.
 *
 * Mirrors the Rust-side probe (`isVisible && !isMinimized`): unlike
 * `document.hidden`, it catches a Tauri window hidden to the tray or minimized
 * on platforms where the webview page-visibility signal lags or stays visible.
 */
export async function isMainWindowActive(): Promise<boolean> {
  if (typeof document !== "undefined" && document.hidden) return false;

  if (!isTauriRuntime()) return true;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const win = getCurrentWindow();
    const [visible, minimized] = await Promise.all([win.isVisible(), win.isMinimized()]);
    return visible && !minimized;
  } catch {
    // If the window API is unavailable, fall back to the webview visibility.
    return true;
  }
}
