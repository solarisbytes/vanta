import { useEffect, useState } from "react";
import { Check, Copy } from "lucide-react";
import { platform } from "@tauri-apps/plugin-os";
import { useTranslation } from "react-i18next";
import { Badge, Button, Icon, Input, Num, Select } from "@/components/ui";
import { MihomoCoreControl } from "@/components/dashboard/MihomoCoreControl";
import { getGlobalShortcutStatus, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type {
  FindProcessMode,
  GlobalShortcutActionStatus,
  GlobalShortcutSettings,
} from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsDivider, SettingsRow, SettingsSwitchRow } from "./SettingsRow";

const FIND_PROCESS_MODES: FindProcessMode[] = ["off", "strict", "always"];
const SHORTCUT_ACTIONS: Array<keyof GlobalShortcutSettings> = [
  "toggleSystemProxy",
  "toggleTun",
  "cycleMode",
  "toggleWindow",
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

function normalizeKey(key: string): string {
  if (key.length === 1) return key.toUpperCase();
  if (key === " ") return "Space";
  if (key.startsWith("Arrow")) return key.slice(5);
  return key;
}

function formatKeyCombo(event: React.KeyboardEvent<HTMLInputElement>): string | null {
  const key = event.key;
  if (["Control", "Shift", "Alt", "Meta"].includes(key)) return null;
  const isMac = isMacPlatform();
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Control");
  if (event.metaKey) parts.push(isMac ? "Command" : "Super");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  const isFunctionKey = /^F([1-9]|1[0-9]|2[0-4])$/i.test(key);
  if (parts.length === 0 && !isFunctionKey) return null;
  parts.push(normalizeKey(key));
  return parts.join("+");
}

export function GeneralSection() {
  const { t } = useTranslation();
  const autostart = useAppStore((s) => s.autostart);
  const silentStart = useAppStore((s) => s.silentStart);
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const pinnedTrayGroups = useAppStore((s) => s.pinnedTrayGroups);
  const globalShortcuts = useAppStore((s) => s.globalShortcuts);
  const controllerAddr = useAppStore((s) => s.controllerAddr);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);
  const [copiedAddr, setCopiedAddr] = useState(false);
  const [shortcutStatuses, setShortcutStatuses] = useState<GlobalShortcutActionStatus[]>([]);

  useEffect(() => {
    let active = true;
    void getGlobalShortcutStatus().then((items) => {
      if (active) setShortcutStatuses(items);
    });
    return () => {
      active = false;
    };
  }, [globalShortcuts]);

  const updateShortcut = (action: keyof GlobalShortcutSettings, value: string | null) => {
    const next: GlobalShortcutSettings = {
      ...globalShortcuts,
      [action]: value && value.trim().length > 0 ? value.trim() : null,
    };
    void updateSettings({ globalShortcuts: next }).then(() => {
      void getGlobalShortcutStatus().then(setShortcutStatuses);
    });
  };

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

        <SettingsDivider>
          <MihomoCoreControl showWhenStopped />
        </SettingsDivider>
      </SettingsSection>

      <SettingsSection label={t("settings.general.shortcuts.section")}>
        {SHORTCUT_ACTIONS.map((action) => {
          const value = globalShortcuts[action] ?? "";
          const status = shortcutStatuses.find((item) => item.action === action);
          const hasConflict = Boolean(value && status && !status.registered && status.error);
          const isRegistered = Boolean(value && status?.registered);
          return (
            <SettingsRow
              key={action}
              title={t(`settings.general.shortcuts.actions.${action}`)}
              description={hasConflict ? (status?.error ?? undefined) : undefined}
            >
              <div className="flex shrink-0 items-center gap-1.5">
                {hasConflict ? (
                  <Badge variant="warning">{t("settings.general.shortcuts.conflict")}</Badge>
                ) : isRegistered ? (
                  <Badge variant="success">{t("settings.general.shortcuts.registered")}</Badge>
                ) : null}
                <Input
                  className="w-40 font-mono text-caption"
                  aria-label={t(`settings.general.shortcuts.actions.${action}`)}
                  value={value}
                  placeholder={t("settings.general.shortcuts.placeholder")}
                  readOnly
                  onKeyDown={(event) => {
                    if (event.key === "Backspace" || event.key === "Delete") {
                      event.preventDefault();
                      updateShortcut(action, null);
                      return;
                    }
                    const combo = formatKeyCombo(event);
                    if (!combo) return;
                    event.preventDefault();
                    updateShortcut(action, combo);
                  }}
                />
                {value && (
                  <Button size="sm" variant="ghost" onClick={() => updateShortcut(action, null)}>
                    {t("settings.general.shortcuts.clear")}
                  </Button>
                )}
              </div>
            </SettingsRow>
          );
        })}
      </SettingsSection>
    </>
  );
}
