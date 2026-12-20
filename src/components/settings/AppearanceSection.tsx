import { useState } from "react";
import { Monitor, Moon, Sun } from "lucide-react";
import { useTranslation } from "react-i18next";
import { platform } from "@tauri-apps/plugin-os";
import { SegmentedControl, Select, Switch } from "@/components/ui";
import { isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import { VALID_LANGUAGES } from "@/stores/uiPersistence";
import type { LanguagePreference, ThemeMode } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow } from "./SettingsRow";

const THEME_OPTIONS: Array<{
  id: ThemeMode;
  labelKey:
    | "settings.appearance.theme.options.system"
    | "settings.appearance.theme.options.light"
    | "settings.appearance.theme.options.dark";
  icon: typeof Sun;
}> = [
  { id: "system", labelKey: "settings.appearance.theme.options.system", icon: Monitor },
  { id: "light", labelKey: "settings.appearance.theme.options.light", icon: Sun },
  { id: "dark", labelKey: "settings.appearance.theme.options.dark", icon: Moon },
];

function isMacPlatform(): boolean {
  if (isTauriRuntime()) {
    try {
      return platform() === "macos";
    } catch {
      // Fall back to the browser hint below when the plugin is unavailable.
    }
  }
  return typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);
}

export function AppearanceSection() {
  const { t } = useTranslation();
  const theme = useAppStore((s) => s.theme);
  const setTheme = useAppStore((s) => s.setTheme);
  const language = useAppStore((s) => s.language);
  const setLanguage = useAppStore((s) => s.setLanguage);
  const traySpeed = useAppStore((s) => s.traySpeed);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [supportsTraySpeed] = useState(isMacPlatform);
  const themeOptions = THEME_OPTIONS.map((option) => ({
    ...option,
    label: t(option.labelKey),
  }));

  return (
    <SettingsSection label={t("settings.appearance.section")}>
      <SettingsRow title={t("settings.appearance.theme.title")}>
        <SegmentedControl
          value={theme}
          options={themeOptions}
          onChange={setTheme}
          ariaLabel={t("settings.appearance.theme.ariaLabel")}
        />
      </SettingsRow>

      <SettingsRow title={t("common.language.label")}>
        <Select
          className="w-auto shrink-0"
          aria-label={t("common.language.label")}
          value={language}
          onChange={(event) => {
            const next = event.target.value as LanguagePreference;
            if (VALID_LANGUAGES.has(next)) setLanguage(next);
          }}
        >
          <option value="system">{t("common.language.system")}</option>
          <option value="zh-CN">{t("common.language.zhCN")}</option>
          <option value="en-US">{t("common.language.enUS")}</option>
        </Select>
      </SettingsRow>

      {supportsTraySpeed && (
        <SettingsRow title={t("settings.appearance.traySpeed.title")}>
          <Switch
            checked={traySpeed}
            onCheckedChange={(checked) => void updateSettings({ traySpeed: checked })}
            label={t("settings.appearance.traySpeed.title")}
          />
        </SettingsRow>
      )}
    </SettingsSection>
  );
}
