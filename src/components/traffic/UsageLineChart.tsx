import { useTranslation } from "react-i18next";
import { buildMonotoneAreaPath, buildMonotoneCurvePath } from "@/lib/chartPath";
import { formatBytes } from "@/lib/format";
import {
  CHART_HIT_BUTTON_CLASS,
  ChartActiveDot,
  ChartCrosshair,
  ChartEmptyOverlay,
  ChartGridLines,
  ChartHeader,
} from "@/components/charts/chartChrome";
import { useChartHover } from "@/components/charts/useChartHover";
import type { UsageTrendPoint } from "./UsageTrendChart";
import { Num, UnstyledButton } from "@/components/ui";

const VIEW_W = 720;
const VIEW_H = 160;
const PAD_TOP = 6;

export function UsageLineChart({
  points,
  visibleCount = points.length,
  ariaLabel,
  idleHint,
  emptyText,
}: {
  points: UsageTrendPoint[];
  /** How many buckets have been observed so far today; later slots stay empty. */
  visibleCount?: number;
  ariaLabel: string;
  idleHint: string;
  emptyText: string;
}) {
  const { t } = useTranslation();
  const totalCount = Math.max(1, points.length);
  const shownCount = Math.max(0, Math.min(visibleCount, points.length));
  const visiblePoints = points.slice(0, shownCount);
  const { activeIndex, containerProps, hitProps } = useChartHover({
    count: points.length,
    limit: shownCount,
    mapping: "bucket",
    resetKey: points[0]?.title ?? "",
  });
  const active = activeIndex != null ? points[activeIndex] : null;

  const maxValue = visiblePoints.reduce(
    (max, point) => Math.max(max, point.upload, point.download),
    0
  );
  const hasData = maxValue > 0;
  const scaleMax = Math.max(1, maxValue);
  const toSvgY = (value: number) => VIEW_H - (value / scaleMax) * (VIEW_H - PAD_TOP);
  const xFor = (index: number) => ((index + 0.5) / totalCount) * VIEW_W;

  const downCoordinates: Array<[number, number]> = visiblePoints.map((point, index) => [
    xFor(index),
    toSvgY(point.download),
  ]);
  const upCoordinates: Array<[number, number]> = visiblePoints.map((point, index) => [
    xFor(index),
    toSvgY(point.upload),
  ]);
  const activeCoordinate = active
    ? {
        downY: toSvgY(active.download),
        upY: toSvgY(active.upload),
      }
    : null;
  const activeLeftPct = activeIndex != null ? ((activeIndex + 0.5) / totalCount) * 100 : 0;
  const singlePointLeftPct = (0.5 / totalCount) * 100;

  return (
    <figure aria-label={ariaLabel}>
      <ChartHeader
        hasData={hasData}
        peak={scaleMax}
        legends={[
          { label: t("traffic.chart.download"), swatchClassName: "rounded-full bg-accent" },
          { label: t("traffic.chart.upload"), swatchClassName: "rounded-full bg-fg-muted/45" },
        ]}
        readout={
          active
            ? t("traffic.chart.readout", {
                title: active.title,
                download: formatBytes(active.download),
                upload: formatBytes(active.upload),
              })
            : idleHint
        }
      />

      <div className="mt-3">
        <div className="relative h-40" {...containerProps}>
          <ChartGridLines />

          {hasData && (
            <svg
              viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
              preserveAspectRatio="none"
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
            >
              {downCoordinates.length > 0 && (
                <>
                  <path
                    d={buildMonotoneAreaPath(downCoordinates, VIEW_H)}
                    fill="var(--accent)"
                    fillOpacity="0.1"
                    stroke="none"
                  />
                  <path
                    d={buildMonotoneCurvePath(downCoordinates)}
                    fill="none"
                    stroke="var(--accent)"
                    strokeWidth="1.75"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                </>
              )}
              {upCoordinates.length > 0 && (
                <path
                  d={buildMonotoneCurvePath(upCoordinates)}
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.35"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  vectorEffect="non-scaling-stroke"
                  className="text-fg-muted/60"
                />
              )}
            </svg>
          )}

          {/* A single observed bucket has no line segment; show its points. */}
          {hasData && shownCount === 1 && (
            <span aria-hidden="true">
              <span
                className="pointer-events-none absolute h-1.5 w-1.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-accent"
                style={{
                  left: `${singlePointLeftPct}%`,
                  top: `${(toSvgY(visiblePoints[0].download) / VIEW_H) * 100}%`,
                }}
              />
              <span
                className="pointer-events-none absolute h-1.5 w-1.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-fg-muted/70"
                style={{
                  left: `${singlePointLeftPct}%`,
                  top: `${(toSvgY(visiblePoints[0].upload) / VIEW_H) * 100}%`,
                }}
              />
            </span>
          )}

          {activeCoordinate && (
            <>
              <ChartCrosshair leftPct={activeLeftPct} />
              <ChartActiveDot
                leftPct={activeLeftPct}
                topPct={(activeCoordinate.downY / VIEW_H) * 100}
                tone="accent"
              />
              <ChartActiveDot
                leftPct={activeLeftPct}
                topPct={(activeCoordinate.upY / VIEW_H) * 100}
                tone="muted"
              />
            </>
          )}

          <div className="absolute inset-0 flex">
            {points.map((point, index) => {
              if (index >= shownCount) {
                return (
                  <span key={point.key} aria-hidden="true" className="h-full min-w-0 flex-1" />
                );
              }
              return (
                <UnstyledButton
                  key={point.key}
                  title={t("traffic.chart.tooltip", {
                    title: point.title,
                    download: formatBytes(point.download),
                    upload: formatBytes(point.upload),
                  })}
                  aria-label={t("traffic.chart.pointAria", {
                    title: point.title,
                    download: formatBytes(point.download),
                    upload: formatBytes(point.upload),
                  })}
                  {...hitProps(index)}
                  className={CHART_HIT_BUTTON_CLASS}
                />
              );
            })}
          </div>

          {!hasData && <ChartEmptyOverlay text={emptyText} />}
        </div>

        <div className="relative mt-1.5 h-3" aria-hidden="true">
          {points.map((point, index) =>
            point.axisLabel ? (
              <Num
                key={point.key}
                className="absolute top-0 -translate-x-1/2 text-caption leading-none whitespace-nowrap text-fg-muted"
                style={{ left: `${((index + 0.5) / totalCount) * 100}%` }}
              >
                {point.axisLabel}
              </Num>
            ) : null
          )}
        </div>
      </div>
    </figure>
  );
}
