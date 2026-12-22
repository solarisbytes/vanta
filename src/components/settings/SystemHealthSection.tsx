import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui";
import { exportLogs, getSystemHealth, runCompatCheck } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { Issue, SystemHealth } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow } from "./SettingsRow";

type IssueKey =
  | "safeMode"
  | "tunFallback"
  | "tunService"
  | "virtualAdapters"
  | "lanBypass"
  | "mtu"
  | "proxyState";

type ActionKey =
  | "clearSafeMode"
  | "retryTun"
  | "enableSystemProxy"
  | "disableSystemProxy"
  | "openNetworkSettings"
  | "openBypassSettings"
  | "exportLogs"
  | "openCompat";

const ISSUE_KEYS: Record<string, IssueKey> = {
  "startup.safe-mode": "safeMode",
  "tun.fallback": "tunFallback",
  "compat.tun-service": "tunService",
  "compat.virtual-adapters": "virtualAdapters",
  "compat.lan-bypass": "lanBypass",
  "compat.mtu": "mtu",
  "compat.proxy-state": "proxyState",
};

const ACTION_KEYS: readonly ActionKey[] = [
  "clearSafeMode",
  "retryTun",
  "enableSystemProxy",
  "disableSystemProxy",
  "openNetworkSettings",
  "openBypassSettings",
  "exportLogs",
  "openCompat",
];

function isActionKey(value: string): value is ActionKey {
  return (ACTION_KEYS as readonly string[]).includes(value);
}

function issueKey(issue: Issue): IssueKey | null {
  return ISSUE_KEYS[issue.id] ?? null;
}

function severityDotClass(severity: Issue["severity"]): string {
  if (severity === "fail") return "size-1.5 rounded-full bg-danger";
  if (severity === "warn") return "size-1.5 rounded-full bg-warning";
  return "size-1.5 rounded-full bg-fg-muted";
}

function downloadLogExport(filename: string, content: string): void {
  const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.style.display = "none";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 0);
}

export function SystemHealthSection() {
  const { t } = useTranslation();
  const coreRunning = useAppStore((s) => s.coreRunning);
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const systemProxy = useAppStore((s) => s.systemProxy);
  const coreStartedAt = useAppStore((s) => s.coreStartedAt);
  const startCore = useAppStore((s) => s.startCore);
  const toggleTun = useAppStore((s) => s.toggleTun);
  const toggleSystemProxy = useAppStore((s) => s.toggleSystemProxy);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const pushToast = useAppStore((s) => s.pushToast);

  const [health, setHealth] = useState<SystemHealth | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const next = await getSystemHealth();
    if (next) setHealth(next);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, coreRunning, tunEnabled, systemProxy, coreStartedAt]);

  const runAction = async (action: ActionKey) => {
    if (busyAction) return;
    setBusyAction(action);
    try {
      switch (action) {
        case "clearSafeMode":
          await startCore();
          break;
        case "retryTun":
          await toggleTun(true);
          break;
        case "enableSystemProxy":
          await toggleSystemProxy(true);
          break;
        case "disableSystemProxy":
          await toggleSystemProxy(false);
          break;
        case "exportLogs": {
          const exported = await exportLogs();
          if (!exported || !exported.content || exported.count === 0) {
            pushToast({ title: t("logs.toast.nothingToExport") });
          } else {
            downloadLogExport(exported.filename, exported.content);
          }
          break;
        }
        case "openCompat": {
          const next = await runCompatCheck();
          if (next) setHealth(next);
          break;
        }
        case "openNetworkSettings":
        case "openBypassSettings":
          setActivePage("settings");
          break;
      }
      await refresh();
    } finally {
      setBusyAction(null);
    }
  };

  const issues = health?.issues ?? [];

  return (
    <SettingsSection label={t("settings.systemHealth.section")}>
      {issues.length === 0 ? (
        <SettingsRow title={t("settings.systemHealth.empty")} />
      ) : (
        issues.map((issue) => {
          const key = issueKey(issue);
          const actions = issue.actions.filter(isActionKey);
          return (
            <SettingsRow
              key={`${issue.id}-${issue.since}`}
              title={
                key
                  ? t(`settings.systemHealth.issues.${key}.title`, {
                      ...issue.params,
                      defaultValue: issue.id,
                    })
                  : issue.id
              }
              titleAccessory={<span className={severityDotClass(issue.severity)} />}
              description={
                key
                  ? t(`settings.systemHealth.issues.${key}.description`, {
                      ...issue.params,
                      defaultValue: "",
                    })
                  : undefined
              }
              descriptionTone={issue.severity === "fail" ? "warning" : "muted"}
            >
              <div className="flex shrink-0 flex-wrap justify-end gap-1.5">
                {actions.map((action) => (
                  <Button
                    key={action}
                    size="xs"
                    variant="secondary"
                    disabled={busyAction !== null}
                    onClick={() => void runAction(action)}
                  >
                    {t(`settings.systemHealth.actions.${action}`)}
                  </Button>
                ))}
              </div>
            </SettingsRow>
          );
        })
      )}
    </SettingsSection>
  );
}
