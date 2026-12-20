import { useTranslation } from "react-i18next";
import { LatencyValue, RowChevron, TextButton } from "@/components/ui";
import { resolveCurrentExit } from "@/lib/currentExit";
import { formatBytes } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import { CoreUptime } from "./CoreUptime";
import { TrafficChart } from "./TrafficChart";

const PROXY_MODE_LABEL_KEYS = {
  rule: "dashboard.proxyModes.rule",
  global: "dashboard.proxyModes.global",
  direct: "dashboard.proxyModes.direct",
} as const;

export function DashboardHero() {
  const { t } = useTranslation();
  const trafficHistory = useAppStore((s) => s.trafficHistory);
  const currentUpload = useAppStore((s) => s.currentUpload);
  const currentDownload = useAppStore((s) => s.currentDownload);
  const totalUpload = useAppStore((s) => s.totalUpload);
  const totalDownload = useAppStore((s) => s.totalDownload);
  const connections = useAppStore((s) => s.connections);
  const mode = useAppStore((s) => s.mode);
  const nodes = useAppStore((s) => s.nodes);
  const systemProxy = useAppStore((s) => s.systemProxy);
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const setActivePage = useAppStore((s) => s.setActivePage);

  // Rule mode has no single "current" policy group. This ranks the terminal
  // proxies actually used by active connections by live throughput, and the
  // tray reads the same helper so both surfaces stay in sync.
  const { mainExit, directConnectionCount, activeConnectionCount } =
    resolveCurrentExit(connections);
  const mainExitName = mainExit?.nodeName ?? null;
  const mainExitGroup = mainExit?.groupName ?? "";
  const activeConnCount = activeConnectionCount;
  const currentNode = mainExitName ? nodes[mainExitName] : undefined;
  const proxyBypassed = !systemProxy && !tunEnabled;
  const directMode = mode === "direct";
  const exitLabel = directMode
    ? t("dashboard.proxyModes.direct")
    : (mainExitName ??
      (directConnectionCount > 0
        ? t("dashboard.proxyModes.direct")
        : activeConnCount > 0
          ? t("dashboard.hero.noProxyExit")
          : t("dashboard.hero.noActiveConnections")));
  return (
    <section aria-label={t("dashboard.hero.sectionLabel")}>
      <div className="min-w-0 border-b border-line pb-3">
        <div className="flex flex-wrap items-center gap-x-2 text-caption text-fg-secondary">
          <span>{t("dashboard.hero.currentExit")}</span>
          {!directMode && (
            <>
              <span aria-hidden="true" className="text-fg-muted/60">
                ·
              </span>
              <span>{t(PROXY_MODE_LABEL_KEYS[mode])}</span>
            </>
          )}
        </div>
        <TextButton
          onClick={() => setActivePage("proxies")}
          className="group mt-1.5 flex w-full max-w-full items-center justify-between gap-2"
        >
          <span className="flex min-w-0 flex-1 items-baseline gap-1.5 text-body font-medium text-fg">
            {!directMode && mainExitName && mainExitGroup ? (
              <>
                <span className="max-w-[40%] shrink-0 truncate text-fg-secondary">
                  {mainExitGroup}
                </span>
                <span aria-hidden="true" className="shrink-0 text-fg-muted/70">
                  →
                </span>
                <span className="min-w-0 truncate">{mainExitName}</span>
              </>
            ) : (
              <span className="min-w-0 truncate">{exitLabel}</span>
            )}
          </span>
          <span className="flex shrink-0 items-center gap-1.5">
            {!directMode && mainExitName && currentNode ? (
              <LatencyValue
                delay={currentNode.delay}
                timeoutLabel={t("dashboard.hero.timeout")}
                className="shrink-0 text-body"
              />
            ) : null}
            <RowChevron />
          </span>
        </TextButton>
        {proxyBypassed && (
          <p className="mt-2 text-xs text-warning">{t("dashboard.hero.proxyBypassed")}</p>
        )}
      </div>

      <TrafficChart data={trafficHistory} download={currentDownload} upload={currentUpload} />

      <div className="mt-4 flex items-center justify-between gap-4 border-t border-line pt-3 text-caption text-fg-secondary">
        <div className="flex flex-wrap items-center gap-x-5 gap-y-1">
          <span>
            {t("dashboard.hero.totalDown")}{" "}
            <span className="tabular-nums">{formatBytes(totalDownload)}</span>
          </span>
          <span>
            {t("dashboard.hero.totalUp")}{" "}
            <span className="tabular-nums">{formatBytes(totalUpload)}</span>
          </span>
          <span>
            {t("dashboard.hero.uptime")} <CoreUptime />
          </span>
        </div>
        <TextButton
          onClick={() => setActivePage("connections")}
          className="group gap-0.5 px-1 py-0.5 text-caption hover:bg-subtle"
        >
          {t("dashboard.hero.activeConnections")}{" "}
          <span className="font-medium text-fg tabular-nums">{activeConnCount}</span>
          <RowChevron />
        </TextButton>
      </div>
    </section>
  );
}
