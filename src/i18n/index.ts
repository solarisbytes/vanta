import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { isTauriRuntime } from "@/services/tauri";
import { INITIAL_UI_STATE } from "@/stores/uiPersistence";
import type { AppLanguage, LanguagePreference } from "@/types/vanta";
import { resources } from "./resources";

const SUPPORTED_LANGUAGES: readonly AppLanguage[] = ["zh-CN", "en-US"];
const DEFAULT_LANGUAGE: AppLanguage = "zh-CN";

function normalizeLanguage(locale: string | null | undefined): AppLanguage {
  return locale?.toLowerCase().startsWith("en") ? "en-US" : DEFAULT_LANGUAGE;
}

function navigatorLocale(): string | null {
  if (typeof navigator === "undefined") return null;
  return navigator.languages?.[0] ?? navigator.language ?? null;
}

function resolveLanguagePreference(
  preference: LanguagePreference,
  systemLocale?: string | null
): AppLanguage {
  if (preference !== "system") return preference;
  return normalizeLanguage(systemLocale ?? navigatorLocale());
}

async function detectSystemLocale(): Promise<string | null> {
  if (isTauriRuntime()) {
    try {
      const { locale } = await import("@tauri-apps/plugin-os");
      const systemLocale = await locale();
      if (systemLocale) return systemLocale;
    } catch {
      // Fall back to the WebView locale when the native plugin is unavailable.
    }
  }
  return navigatorLocale();
}

function syncDocumentLanguage(language: AppLanguage) {
  if (typeof document !== "undefined") {
    document.documentElement.lang = language;
  }
}

const initialLanguage = resolveLanguagePreference(INITIAL_UI_STATE.language);

void i18n.use(initReactI18next).init({
  resources,
  lng: initialLanguage,
  fallbackLng: DEFAULT_LANGUAGE,
  supportedLngs: [...SUPPORTED_LANGUAGES],
  defaultNS: "translation",
  interpolation: { escapeValue: false },
  react: { useSuspense: false },
});

syncDocumentLanguage(initialLanguage);

export async function applyLanguagePreference(
  preference: LanguagePreference
): Promise<AppLanguage> {
  const systemLocale = preference === "system" ? await detectSystemLocale() : null;
  const language = resolveLanguagePreference(preference, systemLocale);
  if (i18n.resolvedLanguage !== language) {
    await i18n.changeLanguage(language);
  }
  syncDocumentLanguage(language);
  return language;
}

export default i18n;
