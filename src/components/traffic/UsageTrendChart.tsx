import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { formatBytes } from "@/lib/format";
import { ChartEmptyOverlay, ChartGridLines, ChartHeader } from "@/components/charts/chartChrome";
import { useChartHover } from "@/components/charts/useChartHover";
import { FOCUS_RING_INSET_CLASS, Num, UnstyledButton } from "@/components/ui";

export interface UsageTrendPoint {
  key: string;
  /** Short x-axis label; an empty string keeps the tick position unlabeled. */
  axisLabel: string;
  /** Full label shown in the hover readout and accessibility text. */
  title: string;
  upload: number;
  download: number;
}

export function UsageTrendChart({
  points,
  ariaLabel,
  idleHint,
  emptyText,
  onSelectPoint,
}: {
  points: UsageTrendPoint[];
  ariaLabel: string;
  idleHint: string;
  emptyText: string;
  /** Provided only for the daily overview: turns each day column into a drill-down. */
  onSelectPoint?: (point: UsageTrendPoint) => void;
}) {
  const { t } = useTranslation();
  const { activeIndex, setActiveIndex, containerProps, hitProps } = useChartHover({
    count: points.length,
    mapping: "none",
    resetKey: points[0]?.key ?? "",
  });
  const active = activeIndex != null ? points[activeIndex] : null;
  const maxTotal = points.reduce((max, point) => Math.max(max, point.upload + point.download), 0);
  const hasData = maxTotal > 0;
  const scaleMax = Math.max(1, maxTotal);
  const selectable = Boolean(onSelectPoint);

  return (
    <figure aria-label={ariaLabel}>
      <ChartHeader
        hasData={hasData}
        peak={scaleMax}
        legends={[
          { label: t("traffic.chart.download"), swatchClassName: "rounded-[2px] bg-accent" },
          { label: t("traffic.chart.upload"), swatchClassName: "rounded-[2px] bg-fg-muted/45" },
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

          <div className="relative flex h-full items-end gap-1">
            {points.map((point, index) => {
              const total = point.upload + point.download;
              const height = total > 0 ? Math.max(2, (total / scaleMax) * 100) : 0;
              const downloadPct = total > 0 ? (point.download / total) * 100 : 0;
              const uploadPct = total > 0 ? (point.upload / total) * 100 : 0;
              const readout = {
                title: point.title,
                download: formatBytes(point.download),
                upload: formatBytes(point.upload),
              };
              return (
                <div
                  key={point.key}
                  className="flex h-full min-w-0 flex-1 items-end justify-center"
                >
                  <UnstyledButton
                    data-usage-day={selectable ? point.key : undefined}
                    title={t("traffic.chart.tooltip", readout)}
                    aria-label={t(
                      selectable ? "traffic.chart.pointAriaSelectable" : "traffic.chart.pointAria",
                      readout
                    )}
                    {...hitProps(index)}
                    onClick={() => {
                      setActiveIndex(index);
                      onSelectPoint?.(point);
                    }}
                    style={{ height: `${height}%` }}
                    className={cn(
                      FOCUS_RING_INSET_CLASS,
                      "relative flex w-[62%] max-w-[28px] cursor-pointer items-end justify-center overflow-hidden rounded-t-[3px]",
                      total === 0 && "min-h-2"
                    )}
                  >
                    {total > 0 && (
                      <>
                        <span
                          className="absolute inset-x-0 bottom-0 block bg-accent"
                          style={{ height: `${downloadPct}%` }}
                        />
                        <span
                          className="absolute inset-x-0 top-0 block bg-fg-muted/45"
                          style={{ height: `${uploadPct}%` }}
                        />
                      </>
                    )}
                  </UnstyledButton>
                </div>
              );
            })}
          </div>

          {!hasData && <ChartEmptyOverlay text={emptyText} />}
        </div>

        <div className="mt-1.5 flex gap-1" aria-hidden="true">
          {points.map((point) => (
            <Num
              key={point.key}
              className="min-w-0 flex-1 text-center text-caption whitespace-nowrap text-fg-muted"
            >
              {point.axisLabel}
            </Num>
          ))}
        </div>
      </div>
    </figure>
  );
}
