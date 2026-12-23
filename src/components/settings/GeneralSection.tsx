import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button, Icon, Num, Select } from "@/components/ui";
import { MihomoCoreControl } from "@/components/dashboard/MihomoCoreControl";
import { useAppStore } from "@/stores/useAppStore";
import type { FindProcessMode } from "@/types/vanta";
import { GlobalShortcutsDrawer } from "./GlobalShortcutsDrawer";
import { SettingsSection } from "./SettingsSection";
import { SettingsDivider, SettingsRow, SettingsRowChevron, SettingsSwitchRow } from "./SettingsRow";

const FIND_PROCESS_MODES: FindProcessMode[] = ["off", "strict", "always"];

export function GeneralSection() {
  const { t } = useTranslation();
  const autostart = useAppStore((s) => s.autostart);
  const silentStart = useAppStore((s) => s.silentStart);
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const pinnedTrayGroups = useAppStore((s) => s.pinnedTrayGroups);
  const globalShortcuts = useAppStore((s) => s.globalShortcuts);
  const controllerAddr = useAppStore((s) => s.controllerAddr);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);
  const pushToast = useAppStore((s) => s.pushToast);
  const [copiedAddr, setCopiedAddr] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const configuredShortcuts = Object.values(globalShortcuts).filter(Boolean).length;

  const handleCopyController = async () => {
    try {
      await navigator.clipboard.writeText(controllerAddr);
      setCopiedAddr(true);
      pushToast({
        title: t("settings.general.copiedControllerAddr"),
        description: controllerAddr,
      });
      window.setTimeout(() => setCopiedAddr(false), 1500);
    } catch {
      pushToast({ title: t("settings.general.copyFailed"), variant: "error" });
    }
  };

  return (
    <>
      <SettingsSection label={t("settings.general.section")}>
        <SettingsSwitchRow
          title={t("settings.general.autostart.title")}
          checked={autostart}
          onCheckedChange={(v) => void updateSettings({ autostart: v })}
        />

        <SettingsSwitchRow
          title={t("settings.general.silentStart.title")}
          checked={silentStart}
          onCheckedChange={(v) => void updateSettings({ silentStart: v })}
        />

        <SettingsRow
          id="settings-find-process-mode"
          title={t("settings.general.findProcessMode.title")}
        >
          <Select
            className="w-auto shrink-0"
            aria-label={t("settings.general.findProcessMode.ariaLabel")}
            value={findProcessMode}
            onChange={(event) =>
              void updateSettings({ findProcessMode: event.target.value as FindProcessMode })
            }
          >
            {FIND_PROCESS_MODES.map((mode) => (
              <option key={mode} value={mode}>
                {t(`settings.general.findProcessMode.options.${mode}`)}
              </option>
            ))}
          </Select>
        </SettingsRow>

        <SettingsRow
          title={t("settings.general.pinnedTrayGroups.title")}
          description={
            pinnedTrayGroups.length > 0
              ? pinnedTrayGroups.join(" · ")
              : t("settings.general.pinnedTrayGroups.hint")
          }
        >
          {pinnedTrayGroups.length > 0 ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void updateSettings({ pinnedTrayGroups: [] })}
            >
              {t("settings.general.pinnedTrayGroups.clear")}
            </Button>
          ) : (
            <span className="text-xs text-fg-muted">
              {t("settings.general.pinnedTrayGroups.empty")}
            </span>
          )}
        </SettingsRow>

        <SettingsRow title={t("settings.general.controllerAddr")}>
          <div className="flex items-center gap-1.5">
            <Num className="text-xs text-fg">{controllerAddr}</Num>
            <Button
              size="icon-md"
              variant="ghost"
              title={t("settings.general.copyControllerAddr")}
              aria-label={t("settings.general.copyControllerAddr")}
              onClick={() => void handleCopyController()}
            >
              {copiedAddr ? <Icon icon={Check} className="text-success" /> : <Icon icon={Copy} />}
            </Button>
          </div>
        </SettingsRow>

        <SettingsRow
          id="settings-global-shortcuts"
          title={t("settings.general.shortcuts.section")}
          description={
            configuredShortcuts > 0
              ? t("settings.general.shortcuts.configured", { count: configuredShortcuts })
              : t("settings.general.shortcuts.hint")
          }
          onClick={() => setShortcutsOpen(true)}
        >
          <SettingsRowChevron />
        </SettingsRow>

        <SettingsRow
          id="settings-onboarding"
          title={t("settings.general.onboarding.title")}
          description={t("settings.general.onboarding.description")}
          onClick={() => setOnboardingOpen(true)}
        >
          <SettingsRowChevron />
        </SettingsRow>

        <SettingsDivider>
          <MihomoCoreControl showWhenStopped />
        </SettingsDivider>
      </SettingsSection>

      <GlobalShortcutsDrawer open={shortcutsOpen} onClose={() => setShortcutsOpen(false)} />
    </>
  );
}
