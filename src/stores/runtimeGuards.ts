import i18n from "@/i18n";
import { isTauriRuntime } from "@/services/tauri";
import type { AppState } from "./appState";

/** Browser previews may simulate desktop actions only in Vite dev builds. */
export function desktopActionAvailable(get: () => AppState): boolean {
  if (isTauriRuntime() || import.meta.env.DEV) return true;
  get().pushToast({ title: i18n.t("rules.test.unavailable"), variant: "error" });
  return false;
}
