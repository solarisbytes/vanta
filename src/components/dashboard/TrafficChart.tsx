import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { buildMonotoneAreaPath, buildMonotoneCurvePath } from "@/lib/chartPath";
import { formatSpeed, splitFormattedValue } from "@/lib/format";
import { Num, UnstyledButton } from "@/components/ui";
import {
  CHART_HIT_BUTTON_CLASS,
  ChartActiveDot,
  ChartCrosshair,
  ChartGridLines,
} from "@/components/charts/chartChrome";
import { useChartHover } from "@/components/charts/useChartHover";
import type { TrafficPoint } from "@/types/vanta";

const VIEW_W = 600;
const VIEW_H = 96;
const PAD_TOP = 8;

export function TrafficChart({
  data,
  download,
  upload,
}: {
  data: TrafficPoint[];
  download: number;
  upload: number;
}) {
  const { t } = useTranslation();
  const { uploadPath, downloadPath, downloadAreaPath, peak, yFor } = useMemo(() => {
    const peakValue = data.reduce(
      (currentPeak, point) => Math.max(currentPeak, point.upload, point.download),
      0
    );
    const maxValue = Math.max(64 * 1024, peakValue);
    const stepX = VIEW_W / Math.max(1, data.length - 1);
    const toSvgY = (value: number) => VIEW_H - (value / maxValue) * (VIEW_H - PAD_TOP);

    const downloadPoints: Array<[number, number]> = data.map((point, index) => [
      index * stepX,
      toSvgY(point.download),
    ]);
    const uploadPoints: Array<[number, number]> = data.map((point, index) => [
      index * stepX,
      toSvgY(point.upload),
    ]);

    return {
      downloadPath: buildMonotoneCurvePath(downloadPoints),
      uploadPath: buildMonotoneCurvePath(uploadPoints),
      downloadAreaPath: buildMonotoneAreaPath(downloadPoints, VIEW_H),
      peak: peakValue,
      yFor: toSvgY,
    };
  }, [data]);

  const { activeIndex, containerProps, hitProps } = useChartHover({
    count: data.length,
    mapping: "nearest",
  });
  const active = activeIndex != null ? { index: activeIndex, point: data[activeIndex] } : null;
  const activeLeftPct = active ? (active.index / Math.max(1, data.length - 1)) * 100 : 0;

  const downloadParts = splitFormattedValue(formatSpeed(download));
  const uploadParts = splitFormattedValue(formatSpeed(upload));
  const readout = active
    ? t("traffic.chart.readout", {
        title: active.point.time,
        download: formatSpeed(active.point.download),
        upload: formatSpeed(active.point.upload),
      })
    : t("dashboard.traffic.idleHint");

  return (
    <figure className="mt-4">
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-2">
        <div className="flex flex-wrap items-baseline gap-x-8 gap-y-2">
          <div className="flex items-baseline gap-2">
            <span className="flex shrink-0 items-center gap-1.5 text-caption text-fg-secondary">
              <span className="h-1.5 w-1.5 rounded-full bg-accent" aria-hidden="true" />
              {t("dashboard.traffic.download")}
            </span>
            <span className="flex w-[108px] shrink-0 items-baseline gap-1">
              <span className="text-display-sm leading-none font-semibold tracking-tight text-fg tabular-nums">
                {downloadParts.value}
              </span>
              <span className="text-caption text-fg-muted">{downloadParts.unit}</span>
            </span>
          </div>
          <div className="flex items-baseline gap-2">
            <span className="flex shrink-0 items-center gap-1.5 text-caption text-fg-secondary">
              <span className="h-1.5 w-1.5 rounded-full bg-fg-muted/70" aria-hidden="true" />
              {t("dashboard.traffic.upload")}
            </span>
            <span className="flex w-[108px] shrink-0 items-baseline gap-1">
              <span className="text-display-sm leading-none font-semibold tracking-tight text-fg tabular-nums">
                {uploadParts.value}
              </span>
              <span className="text-caption text-fg-muted">{uploadParts.unit}</span>
            </span>
          </div>
        </div>
        <span className="text-caption text-fg-muted">
          {t("dashboard.traffic.peak")}{" "}
          <span className="tabular-nums text-fg-secondary">{formatSpeed(peak)}</span>
        </span>
      </div>
      <Num
        as="div"
        className="mt-1 flex min-h-4 min-w-0 items-center justify-end text-caption text-fg-muted"
      >
        <span className="min-w-0 truncate text-fg-secondary">{readout}</span>
      </Num>

      <div className="relative mt-2 h-24" {...containerProps}>
        <ChartGridLines />
        <svg
          viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
          preserveAspectRatio="none"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
        >
          <path d={downloadAreaPath} fill="var(--accent)" fillOpacity="0.12" stroke="none" />
          <path
            d={uploadPath}
            fill="none"
            stroke="currentColor"
            strokeWidth="1.25"
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
            className="text-fg-muted/60"
          />
          <path
            d={downloadPath}
            fill="none"
            stroke="var(--accent)"
            strokeWidth="1.5"
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        </svg>

        {active && (
          <>
            <ChartCrosshair leftPct={activeLeftPct} />
            <ChartActiveDot
              leftPct={activeLeftPct}
              topPct={(yFor(active.point.download) / VIEW_H) * 100}
              tone="accent"
            />
            <ChartActiveDot
              leftPct={activeLeftPct}
              topPct={(yFor(active.point.upload) / VIEW_H) * 100}
              tone="muted"
            />
          </>
        )}

        <div className="absolute inset-0 flex">
          {data.map((point, index) => (
            <UnstyledButton
              key={index}
              title={t("traffic.chart.tooltip", {
                title: point.time,
                download: formatSpeed(point.download),
                upload: formatSpeed(point.upload),
              })}
              aria-label={t("traffic.chart.pointAria", {
                title: point.time,
                download: formatSpeed(point.download),
                upload: formatSpeed(point.upload),
              })}
              {...hitProps(index)}
              className={CHART_HIT_BUTTON_CLASS}
            />
          ))}
        </div>
      </div>

      <figcaption className="mt-1.5 grid grid-cols-3 text-caption text-fg-muted">
        <span>{t("dashboard.traffic.ago60s")}</span>
        <span className="text-center">{t("dashboard.traffic.ago30s")}</span>
        <span className="text-right">{t("dashboard.traffic.now")}</span>
      </figcaption>
    </figure>
  );
}
