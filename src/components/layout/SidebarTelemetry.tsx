import { useMemo } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { useTranslation } from "react-i18next";
import { buildMonotoneAreaPath, buildMonotoneCurvePath } from "@/lib/chartPath";
import { cn } from "@/lib/cn";
import { formatSpeed } from "@/lib/format";
import { proxyModeLabel } from "@/lib/proxyModes";
import { useAppStore } from "@/stores/useAppStore";
import { Icon, Num } from "@/components/ui";

export function SidebarTelemetry({ collapsed }: { collapsed: boolean }) {
  const { t } = useTranslation();
  const coreRunning = useAppStore((s) => s.coreRunning);
  const mode = useAppStore((s) => s.mode);
  const trafficHistory = useAppStore((s) => s.trafficHistory);
  const currentDownload = useAppStore((s) => s.currentDownload);
  const currentUpload = useAppStore((s) => s.currentUpload);

  const { downloadPath, uploadPath, downloadAreaPath } = useMemo(() => {
    const width = 200;
    const height = 32;
    const padTop = 3;
    const peak = trafficHistory.reduce(
      (max, point) => Math.max(max, point.upload, point.download),
      0
    );
    const maxValue = Math.max(32 * 1024, peak);
    const stepX = width / Math.max(1, trafficHistory.length - 1);
    const toY = (value: number) => height - (value / maxValue) * (height - padTop);
    const downloadPoints = trafficHistory.map(
      (point, index) => [index * stepX, toY(point.download)] as [number, number]
    );
    const uploadPoints = trafficHistory.map(
      (point, index) => [index * stepX, toY(point.upload)] as [number, number]
    );
    return {
      downloadPath: buildMonotoneCurvePath(downloadPoints),
      uploadPath: buildMonotoneCurvePath(uploadPoints),
      downloadAreaPath: buildMonotoneAreaPath(downloadPoints, height),
    };
  }, [trafficHistory]);

  const trafficTitle = `${t("dashboard.traffic.download")} ${formatSpeed(currentDownload)} · ${t(
    "dashboard.traffic.upload"
  )} ${formatSpeed(currentUpload)}`;

  return (
    <div className="border-t border-line p-2.5">
      {!collapsed ? (
        <>
          <svg
            viewBox="0 0 200 32"
            preserveAspectRatio="none"
            role="img"
            aria-label={trafficTitle}
            className="mb-2 block h-8 w-full overflow-visible"
          >
            <title>{trafficTitle}</title>
            <path d={downloadAreaPath} fill="var(--accent)" fillOpacity="0.12" stroke="none" />
            <path
              d={uploadPath}
              fill="none"
              stroke="currentColor"
              strokeWidth="1.1"
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
              className="text-fg-muted/60"
            />
            <path
              d={downloadPath}
              fill="none"
              stroke="var(--accent)"
              strokeWidth="1.3"
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
            />
          </svg>
          <div className="mb-1 flex items-center justify-between gap-2 px-1 text-caption leading-4">
            <span
              className="flex min-w-0 items-center gap-1.5"
              title={t("dashboard.traffic.download")}
            >
              <Icon
                icon={ArrowDown}
                size="xs"
                className="shrink-0 text-accent"
                aria-hidden="true"
              />
              <Num className="truncate text-fg">{formatSpeed(currentDownload)}</Num>
            </span>
            <span
              className="flex min-w-0 items-center gap-1.5"
              title={t("dashboard.traffic.upload")}
            >
              <Icon
                icon={ArrowUp}
                size="xs"
                className="shrink-0 text-fg-muted"
                aria-hidden="true"
              />
              <Num className="truncate text-fg-secondary">{formatSpeed(currentUpload)}</Num>
            </span>
          </div>
          <div className="flex items-center justify-between px-1 py-0.5 text-caption">
            <span className="flex items-center gap-1.5 font-medium text-fg-secondary">
              <span
                className={cn("h-1.5 w-1.5 rounded-full", coreRunning ? "bg-success" : "bg-danger")}
              />
              {coreRunning ? t("sidebar.telemetry.running") : t("sidebar.telemetry.stopped")}
            </span>
            <span className="text-fg-secondary">{proxyModeLabel(mode)}</span>
          </div>
        </>
      ) : (
        <div className="flex flex-col items-center gap-1.5">
          <span
            className={cn("h-2 w-2 rounded-full", coreRunning ? "bg-success" : "bg-danger")}
            title={
              coreRunning ? t("sidebar.telemetry.coreRunning") : t("sidebar.telemetry.coreStopped")
            }
            role="status"
            aria-label={
              coreRunning ? t("sidebar.telemetry.coreRunning") : t("sidebar.telemetry.coreStopped")
            }
          />
        </div>
      )}
    </div>
  );
}
