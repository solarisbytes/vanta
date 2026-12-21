import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button, Icon, Num, Select } from "@/components/ui";
import { MihomoCoreControl } from "@/components/dashboard/MihomoCoreControl";
import { useAppStore } from "@/stores/useAppStore";
import type { FindProcessMode } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsDivider, SettingsRow, SettingsSwitchRow } from "./SettingsRow";

const FIND_PROCESS_MODES: FindProcessMode[] = ["off", "strict", "always"];

export function GeneralSection() {
  const { t } = useTranslation();
  const autostart = useAppStore((s) => s.autostart);
  const silentStart = useAppStore((s) => s.silentStart);
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const controllerAddr = useAppStore((s) => s.controllerAddr);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);
  const [copiedAddr, setCopiedAddr] = useState(false);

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

      <SettingsDivider>
        <MihomoCoreControl showWhenStopped />
      </SettingsDivider>
    </SettingsSection>
  );
}
