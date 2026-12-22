import { useEffect, useState, type ReactNode } from "react";
import { X } from "lucide-react";
import { platform } from "@tauri-apps/plugin-os";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DetailRow,
  DrawerSection,
  DrawerSections,
  Icon,
  Input,
  RightDrawer,
} from "@/components/ui";
import { getGlobalShortcutStatus, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { GlobalShortcutActionStatus, GlobalShortcutSettings } from "@/types/vanta";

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
    } catch {}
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

export function GlobalShortcutsDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const globalShortcuts = useAppStore((s) => s.globalShortcuts);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [statuses, setStatuses] = useState<GlobalShortcutActionStatus[]>([]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    void getGlobalShortcutStatus().then((items) => {
      if (active) setStatuses(items);
    });
    return () => {
      active = false;
    };
  }, [open, globalShortcuts]);

  const updateShortcut = (action: keyof GlobalShortcutSettings, value: string | null) => {
    void updateSettings({
      globalShortcuts: { ...globalShortcuts, [action]: value?.trim() || null },
    });
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("settings.general.shortcuts.section")}
      closeLabel={t("settings.common.close")}
      className="max-w-md"
    >
      <DrawerSections>
        <DrawerSection
          title={t("settings.general.shortcuts.listTitle")}
          description={t("settings.general.shortcuts.captureHint")}
        >
          <div className="border-y border-line">
            {SHORTCUT_ACTIONS.map((action) => {
              const value = globalShortcuts[action] ?? "";
              const actionLabel = t(`settings.general.shortcuts.actions.${action}`);
              const status = statuses.find((item) => item.action === action);
              const hasConflict = Boolean(value && status && !status.registered && status.error);
              const isRegistered = Boolean(value && status?.registered);

              let statusBadge: ReactNode = null;
              if (hasConflict) {
                statusBadge = (
                  <Badge variant="warning">{t("settings.general.shortcuts.conflict")}</Badge>
                );
              } else if (isRegistered) {
                statusBadge = (
                  <Badge variant="success">{t("settings.general.shortcuts.registered")}</Badge>
                );
              }

              return (
                <DetailRow
                  key={action}
                  title={actionLabel}
                  description={hasConflict ? status?.error || undefined : undefined}
                  descriptionTone="warning"
                >
                  <div className="flex shrink-0 items-center gap-1.5">
                    {statusBadge}
                    <Input
                      className="text-center text-caption"
                      containerClassName="w-36 shrink-0"
                      clearable={false}
                      aria-label={actionLabel}
                      value={value}
                      placeholder={t("settings.general.shortcuts.placeholder")}
                      readOnly
                      onKeyDown={(event) => {
                        if (event.key === "Escape") {
                          event.currentTarget.blur();
                          return;
                        }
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
                    {value ? (
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        className="text-fg-muted hover:text-danger"
                        aria-label={t("settings.general.shortcuts.clearAria", {
                          action: actionLabel,
                        })}
                        onClick={() => updateShortcut(action, null)}
                      >
                        <Icon icon={X} />
                      </Button>
                    ) : null}
                  </div>
                </DetailRow>
              );
            })}
          </div>
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
