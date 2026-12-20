import { useState } from "react";
import { Play, RotateCw, Square } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button, ConfirmDialog, Icon, TextButton } from "@/components/ui";
import { cn } from "@/lib/cn";
import { formatBytes, formatCoreVersion, formatDateTime } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import { CoreUptime } from "./CoreUptime";
import { MemoryChart } from "./MemoryChart";

function CoreStatusSummary({ running, version }: { running: boolean; version: string }) {
  const { t } = useTranslation();
  return (
    <div className="min-w-0">
      <div className="flex items-center gap-2">
        <span className="text-body font-medium text-fg">{t("dashboard.core.title")}</span>
        <span className="flex items-center gap-1.5">
          <span
            className={cn(
              "h-1.5 w-1.5 shrink-0 rounded-full",
              running ? "bg-success" : "bg-fg-muted/60"
            )}
            aria-hidden="true"
          />
          <span className="text-caption text-fg-secondary">
            {running ? t("dashboard.core.running") : t("dashboard.core.stopped")}
          </span>
        </span>
      </div>
      <div className="mt-0.5 text-caption text-fg-secondary tabular-nums">
        {formatCoreVersion(version)}
      </div>
    </div>
  );
}

/**
 * Mihomo core status + actions. Shared by the Dashboard overview and Settings
 * so both surfaces show the same status, version, actions and details.
 */
export function MihomoCoreControl({ showWhenStopped = false }: { showWhenStopped?: boolean }) {
  const { t } = useTranslation();
  const coreRunning = useAppStore((s) => s.coreRunning);
  const coreVersion = useAppStore((s) => s.coreVersion);
  const coreStartedAt = useAppStore((s) => s.coreStartedAt);
  const controllerAddr = useAppStore((s) => s.controllerAddr);
  const mixedPort = useAppStore((s) => s.mixedPort);
  const memoryBytes = useAppStore((s) => s.memoryBytes);
  const memoryHistory = useAppStore((s) => s.memoryHistory);
  const serviceBusy = useAppStore((s) => s.serviceBusy);
  const restartCore = useAppStore((s) => s.restartCore);
  const stopCore = useAppStore((s) => s.stopCore);
  const startCore = useAppStore((s) => s.startCore);
  const [confirmAction, setConfirmAction] = useState<"stop" | "restart" | null>(null);
  const [coreExpanded, setCoreExpanded] = useState(false);
  const coreDetailsToggleLabel = t(
    coreExpanded ? "dashboard.core.collapseDetails" : "dashboard.core.expandDetails"
  );

  if (!coreRunning) {
    if (!showWhenStopped) return null;
    return (
      <div className="flex items-center justify-between gap-4 px-3 py-3">
        <CoreStatusSummary running={false} version={coreVersion} />
        <Button
          size="sm"
          variant="secondary"
          disabled={serviceBusy}
          onClick={() => void startCore()}
        >
          <Icon icon={Play} />
          {t("dashboard.coreStopped.start")}
        </Button>
      </div>
    );
  }

  return (
    <>
      <div className="px-3 py-3">
        <div className="flex items-center justify-between gap-4">
          <TextButton
            aria-expanded={coreExpanded}
            title={coreDetailsToggleLabel}
            onClick={() => setCoreExpanded((v) => !v)}
            className="min-w-0 flex-1 justify-between gap-2 rounded-md focus-visible:ring-inset"
          >
            <CoreStatusSummary running version={coreVersion} />
          </TextButton>
          <div className="flex shrink-0 items-center gap-1">
            <Button
              size="sm"
              variant="ghost"
              disabled={serviceBusy}
              onClick={() => setConfirmAction("restart")}
            >
              <Icon icon={RotateCw} />
              {t("dashboard.core.restart")}
            </Button>
            <Button
              size="sm"
              variant="danger"
              disabled={serviceBusy}
              onClick={() => setConfirmAction("stop")}
            >
              <Icon icon={Square} size="xs" className="fill-current" />
              {t("dashboard.core.stop")}
            </Button>
          </div>
        </div>

        {coreExpanded && (
          <>
            <dl className="mt-3 grid grid-cols-[64px_1fr] gap-x-4 gap-y-1.5 text-caption">
              <dt className="text-fg-secondary">{t("dashboard.core.version")}</dt>
              <dd className="truncate text-fg tabular-nums">{formatCoreVersion(coreVersion)}</dd>
              {coreStartedAt != null && (
                <>
                  <dt className="text-fg-secondary">{t("dashboard.core.uptime")}</dt>
                  <dd className="text-fg">
                    <CoreUptime />
                  </dd>
                  <dt className="text-fg-secondary">{t("dashboard.core.startedAt")}</dt>
                  <dd className="truncate text-fg tabular-nums">{formatDateTime(coreStartedAt)}</dd>
                </>
              )}
              <dt className="text-fg-secondary">{t("dashboard.core.controller")}</dt>
              <dd className="truncate text-fg tabular-nums">{controllerAddr}</dd>
              <dt className="text-fg-secondary">{t("dashboard.core.mixedPort")}</dt>
              <dd className="text-fg tabular-nums">{mixedPort}</dd>
              <dt className="text-fg-secondary">{t("dashboard.core.memory")}</dt>
              <dd className="text-fg tabular-nums">{formatBytes(memoryBytes)}</dd>
            </dl>
            <MemoryChart data={memoryHistory} />
          </>
        )}
      </div>

      <ConfirmDialog
        open={confirmAction === "stop"}
        title={t("dashboard.core.stopConfirm.title")}
        description={t("dashboard.core.stopConfirm.description")}
        confirmText={t("dashboard.core.stopConfirm.confirm")}
        onCancel={() => setConfirmAction(null)}
        onConfirm={async () => {
          await stopCore();
          setConfirmAction(null);
        }}
      />
      <ConfirmDialog
        open={confirmAction === "restart"}
        title={t("dashboard.core.restartConfirm.title")}
        description={t("dashboard.core.restartConfirm.description")}
        confirmText={t("dashboard.core.restartConfirm.confirm")}
        onCancel={() => setConfirmAction(null)}
        onConfirm={async () => {
          await restartCore();
          setConfirmAction(null);
        }}
      />
    </>
  );
}
