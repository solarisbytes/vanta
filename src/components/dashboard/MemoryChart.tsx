import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { buildMonotoneAreaPath, buildMonotoneCurvePath } from "@/lib/chartPath";
import { formatBytes } from "@/lib/format";
import { UnstyledButton } from "@/components/ui";
import {
  CHART_HIT_BUTTON_CLASS,
  ChartActiveDot,
  ChartCrosshair,
  ChartGridLines,
  ChartHeader,
} from "@/components/charts/chartChrome";
import { useChartHover } from "@/components/charts/useChartHover";

const VIEW_W = 600;
const VIEW_H = 56;
const PAD_TOP = 6;
const MIN_SCALE_BYTES = 16 * 1024 * 1024;

/** 60-second core memory (Go heap in use) sparkline for the core details panel. */
export function MemoryChart({ data }: { data: number[] }) {
  const { t } = useTranslation();
  // A single sample has no span to draw; repeat it so the line stays flat.
  const series = useMemo(() => (data.length === 1 ? [data[0], data[0]] : data), [data]);
  const { linePath, areaPath, peak, yFor } = useMemo(() => {
    const peakValue = series.reduce((max, value) => Math.max(max, value), 0);
    const scaleMax = Math.max(MIN_SCALE_BYTES, peakValue);
    const stepX = VIEW_W / Math.max(1, series.length - 1);
    const toSvgY = (value: number) => VIEW_H - (value / scaleMax) * (VIEW_H - PAD_TOP);
    const points: Array<[number, number]> = series.map((value, index) => [
      index * stepX,
      toSvgY(value),
    ]);
    return {
      linePath: buildMonotoneCurvePath(points),
      areaPath: buildMonotoneAreaPath(points, VIEW_H),
      peak: peakValue,
      yFor: toSvgY,
    };
  }, [series]);
  const hasData = peak > 0;

  const { activeIndex, containerProps, hitProps } = useChartHover({
    count: series.length,
    mapping: "nearest",
  });
  const active = activeIndex != null ? { index: activeIndex, value: series[activeIndex] } : null;
  const sampleTime = (index: number) => {
    // Align with the 60s/30s/now axis ticks: the newest sample is "now", the oldest 60s ago.
    const secondsAgo = data.length === 1 ? 0 : series.length - index;
    return secondsAgo <= 1
      ? t("dashboard.core.memoryChart.now")
      : t("common.time.secondsAgo", { value: secondsAgo });
  };
  const activeLeftPct = active ? (active.index / Math.max(1, series.length - 1)) * 100 : 0;

  return (
    <figure className="mt-3" aria-label={t("dashboard.core.memoryChart.label")}>
      {hasData ? (
        <>
          <ChartHeader
            hasData
            peak={peak}
            legends={[
              {
                label: t("dashboard.core.memoryChart.legend"),
                swatchClassName: "rounded-full bg-accent",
              },
            ]}
            readout={
              active
                ? t("dashboard.core.memoryChart.readout", {
                    time: sampleTime(active.index),
                    value: formatBytes(active.value),
                  })
                : t("dashboard.core.memoryChart.idleHint")
            }
          />
          <div className="relative mt-2 h-14" {...containerProps}>
            <ChartGridLines />
            <svg
              viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
              preserveAspectRatio="none"
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
            >
              <path d={areaPath} fill="var(--accent)" fillOpacity="0.12" stroke="none" />
              <path
                d={linePath}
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
                  topPct={(yFor(active.value) / VIEW_H) * 100}
                  tone="accent"
                />
              </>
            )}

            <div className="absolute inset-0 flex">
              {series.map((value, index) => {
                const time = sampleTime(index);
                return (
                  <UnstyledButton
                    key={index}
                    title={t("dashboard.core.memoryChart.tooltip", {
                      time,
                      value: formatBytes(value),
                    })}
                    aria-label={t("dashboard.core.memoryChart.pointAria", {
                      time,
                      value: formatBytes(value),
                    })}
                    {...hitProps(index)}
                    className={CHART_HIT_BUTTON_CLASS}
                  />
                );
              })}
            </div>
          </div>
        </>
      ) : (
        <div className="flex h-14 items-center justify-center text-caption text-fg-muted">
          {t("dashboard.core.memoryChart.pending")}
        </div>
      )}
      <figcaption className="mt-1 grid grid-cols-3 text-caption text-fg-muted">
        <span>{t("dashboard.core.memoryChart.ago60s")}</span>
        <span className="text-center">{t("dashboard.core.memoryChart.ago30s")}</span>
        <span className="text-right">{t("dashboard.core.memoryChart.now")}</span>
      </figcaption>
    </figure>
  );
}
